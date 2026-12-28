//! Application services: the app's own classes that are neither handlers, models, jobs,
//! commands nor policies (value objects, engines, helpers, interfaces, enums under `app/**` and
//! `Modules/**`), translated by rules into plain Rust modules over PHP's value semantics
//! (`src/php_rt.rs`, copied from `templates/laravel-rust/php_rt.rs`).
//!
//! - A class becomes a struct with an `impl`; an interface a trait; promoted constructor
//!   parameters fields; class constants associated constants (arrays: functions); static
//!   methods associated functions. Every method returns `php_rt::Result<T>`: any PHP call can
//!   throw (`TypeError`, `DivisionByZeroError`, an exception the body throws).
//! - Types come from the PHP type hints: `int` is `i64`, `float` `f64`, `string` `php_rt::Str`
//!   (bytes), `bool` `bool`, an app class its struct, `?T` `Option<T>`. Arrays and `mixed` are
//!   `php_rt::Value` (an ordered PHP array with PHP's semantics); the docblock shapes
//!   (`list<int>`, `array{a: int}`) are recorded in the catalog. A value read out of an array
//!   enters a typed slot through PHP's `strict_types` check (`TypeError` otherwise).
//! - Objects of a class with a mutating method are passed as `&mut`, others as `&`; an object
//!   of a mutable class may live in a local or a parameter, not in an array (that would alias).
//! - A method is translated in full or not at all; one that isn't fails with
//!   `Cognate\NotTranslated`, and the report says why with file and line.
//!
//! The catalog ([`Catalog`]) tells the handler translator how to build a service (its
//! constructor, the container bindings from `app/Providers/*ServiceProvider.php`) and how to
//! call each method (Rust name, receiver, parameter and return types).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde::Serialize;

use crate::facts::Facts;
use crate::hooks;
use crate::ir;
use crate::names;
use crate::php::{self, AssignOp, BinOp, ClassKind, Expr, FunctionLike, Stmt, UnOp, Visibility};
use crate::php_ir::{self as pi, ExprKind as K, RtFn, member_key as key};
use crate::report::{Coverage, Gap, GapClass, Kind, Status, Unit};

mod copies;
mod objects;

/// What [`analyze`] produces.
pub struct Output {
    pub modules: Vec<ir::ServiceModule>,
    pub units: Vec<Unit>,
    pub coverage: Coverage,
    pub catalog: Catalog,
    /// The literal keys the services read with `config()` (`app.key`).
    pub config_keys: BTreeSet<String>,
    /// What each member of the services runs ([`ir::App::service_calls`]).
    pub calls: BTreeMap<String, BTreeSet<String>>,
}

pub(crate) mod identity;

/// How generated code reaches a translated service.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Catalog {
    /// PHP class -> its Rust counterpart.
    pub classes: BTreeMap<String, CatalogClass>,
    /// The translator's view of every class, for expressions a body hands to these rules
    /// ([`island_expr`], [`island_stmts`]).
    #[serde(skip)]
    pub(crate) world: Option<std::rc::Rc<World>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogClass {
    /// The class as the tree names it (its module and identifier: `shop_pricing`, `PriceTable`).
    pub class: pi::ClassRef,
    /// `class`, `interface` (a trait) or `enum`.
    pub kind: String,
    /// A class with a mutating method: passed as `&mut`.
    pub mutable: bool,
    /// The constructor (`new`), `None` for interfaces and enums.
    pub constructor: Option<CatalogMethod>,
    /// Container bindings found in the service providers.
    pub bindings: Vec<Binding>,
    /// PHP method name (lower-case) -> how to call it.
    pub methods: BTreeMap<String, CatalogMethod>,
    /// Public constants: PHP name -> the read of the constant (`php_ir`).
    pub constants: BTreeMap<String, pi::Expr>,
    /// Public properties: PHP name -> (field, type).
    pub properties: BTreeMap<String, (pi::Member, pi::Ty)>,
    /// A container singleton the app's service providers fill: its `cognate_booted()` builds it
    /// as they leave it.
    pub booted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogMethod {
    pub php: String,
    pub rust: String,
    /// `static`, `ref` (`&self`) or `mut` (`&mut self`).
    pub receiver: String,
    pub params: Vec<CatalogParam>,
    /// The return type.
    pub ret: pi::Ty,
    /// The return type as the report shows it (the Rust target's spelling, `php_rt::Value`):
    /// report text only.
    pub ret_shown: String,
    /// The body was translated; `false`: it returns `Cognate\NotTranslated`.
    pub translated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogParam {
    pub php: String,
    /// The parameter's type.
    pub ty: pi::Ty,
    /// The type as the report shows it (the Rust target's spelling: `i64`, `&Recipe`,
    /// `&mut dyn Oven`, `php_rt::Value`): report text only.
    pub shown: String,
    /// The PHP default, a literal (callers that leave the parameter out pass it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<pi::DefaultLit>,
    /// The docblock type (`list<array{counter:int, hmac:string}>`), when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Binding {
    /// `singleton` or `bind`.
    pub kind: String,
    /// The concrete class, when the binding names one (`bind(I::class, C::class)`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concrete: Option<String>,
    /// Bound with a closure (built by code the catalog doesn't describe).
    pub closure: bool,
    pub source: String,
}

// ---------------------------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------------------------

/// A translated type.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum T {
    Int,
    Float,
    Str,
    Bool,
    /// `php_rt::Value`: arrays, `mixed`, untyped.
    Value,
    /// The type of `null` before it meets a slot.
    Null,
    Void,
    /// Diverges (`throw`).
    Never,
    /// An app class, interface or enum (PHP name).
    Obj(String),
    Opt(Box<T>),
}

/// Whether a PHP value of type `ty` may be a text.
fn may_be_text(ty: &T) -> bool {
    match ty {
        T::Opt(inner) => may_be_text(inner),
        _ => matches!(ty, T::Str | T::Value),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CKind {
    Class,
    Interface,
    Enum,
}

#[derive(Debug, Clone)]
struct PropInfo {
    php: String,
    rust: String,
    /// Keep the original hint when a class outside the service catalog fell back to Value.
    hint: Option<String>,
    ty: T,
    public: bool,
    default: Option<Expr>,
    promoted: bool,
}

#[derive(Debug, Clone)]
struct ParamInfo {
    php: String,
    rust: String,
    ty: T,
    default: Option<Expr>,
    doc: Option<String>,
}

#[derive(Debug, Clone)]
struct MethodInfo {
    php: String,
    rust: String,
    is_static: bool,
    public: bool,
    params: Vec<ParamInfo>,
    ret: T,
    mut_self: bool,
    func: FunctionLike,
    /// A hint the translator can't type, with the gap it gives.
    sig_gap: Option<Gap>,
    /// An inherited method: the app class that declares it (`self::` names it) and its file.
    declared: Option<(String, String)>,
}

impl MethodInfo {
    /// The file the method's body is in (an inherited method's is its declaring class's).
    fn file<'a>(&'a self, class: &'a ClassInfo) -> &'a str {
        self.declared
            .as_ref()
            .map_or(class.file.as_str(), |(_, f)| f.as_str())
    }
}

#[derive(Debug, Clone)]
struct ClassInfo {
    fqn: String,
    file: String,
    line: u32,
    kind: CKind,
    rust: String,
    module: String,
    strict: bool,
    props: Vec<PropInfo>,
    consts: Vec<(String, Expr, bool)>,
    methods: BTreeMap<String, MethodInfo>,
    implements: Vec<String>,
    /// The class it extends (resolved), for `parent::` calls.
    extends: Option<String>,
    cases: Vec<(String, Option<Expr>)>,
    backing: Option<String>,
    gaps: Vec<Gap>,
    doc: Option<String>,
    /// `abstract class`: never instantiated.
    is_abstract: bool,
}

impl ClassInfo {
    fn prop(&self, name: &str) -> Option<&PropInfo> {
        self.props.iter().find(|p| p.php == name)
    }
    fn method(&self, name: &str) -> Option<&MethodInfo> {
        self.methods.get(&name.to_ascii_lowercase())
    }
}

#[derive(Debug)]
pub(crate) struct World {
    /// [`Facts::php_answers`].
    php_answers: bool,
    objects: objects::ObjectFacts,
    /// Positions of arguments that become fields of the constructed object.
    retained: BTreeMap<String, BTreeSet<usize>>,
    /// Public field getters that a strict null test can read without copying.
    null_fields: BTreeMap<String, pi::Member>,
    /// Dispatch edges for translated services only. The object facts also
    /// cover implementations owned by other generators.
    service_implementors: BTreeMap<String, BTreeSet<String>>,
    classes: BTreeMap<String, ClassInfo>,
    /// PHP model classes (Eloquent), for gap wording.
    models: BTreeSet<String>,
    /// Every class declared in the app's own sources (`app/**`, `Modules/**`), including the
    /// directories other generators own (`app/Exceptions`, `app/Http`, ...): a class there is
    /// the app's, never a third-party package's.
    app_classes: BTreeSet<String>,
    /// Container singletons the app's service providers fill, built by `cognate_booted()`.
    booted: BTreeSet<String>,
    /// Methods translated in full together with every method of the app's classes they call
    /// (`Class::method`, method lower-cased; constructors as `__construct`): calling one never
    /// reaches a method that answers `Cognate\NotTranslated`.
    fully: BTreeSet<String>,
    /// Those of `fully` that run no interface's method, at any depth: each call names the one
    /// method it runs.
    known: BTreeSet<String>,
    /// The container bindings the app's service providers make, by abstract.
    bindings: BTreeMap<String, Vec<Binding>>,
    /// Why the app's PHP versions don't settle how a float is rounded
    /// ([`crate::php_range::Range::rounding`]), as a gap's evidence.
    rounding_gap: Option<String>,
    /// The app's files, and whether each writes a text that is a number another way than PHP
    /// writes an integer ([`crate::written_list::writes_numbers`]).
    writes_numbers: BTreeMap<String, bool>,
}

impl World {
    fn class(&self, fqn: &str) -> Option<&ClassInfo> {
        self.classes.get(fqn)
    }

    /// Whether objects of `fqn` are passed as `&mut`: a class with a `&mut self` method, an
    /// interface with one.
    fn mutable(&self, fqn: &str) -> bool {
        self.class(fqn)
            .is_some_and(|c| c.methods.values().any(|m| m.mut_self))
    }

    pub(crate) fn is_enum(&self, fqn: &str) -> bool {
        self.class(fqn).is_some_and(|c| c.kind == CKind::Enum)
    }

    fn is_interface(&self, fqn: &str) -> bool {
        self.class(fqn).is_some_and(|c| c.kind == CKind::Interface)
    }

    /// The Rust type of a value of type `t` held in a field, local or return.
    fn owned(&self, t: &T) -> String {
        match t {
            T::Int => "i64".to_owned(),
            T::Float => "f64".to_owned(),
            T::Str => "php_rt::Str".to_owned(),
            T::Bool => "bool".to_owned(),
            T::Value | T::Null => "php_rt::Value".to_owned(),
            T::Void | T::Never => "()".to_owned(),
            T::Obj(c) if self.is_interface(c) => self
                .class(c)
                .map(|c| format!("Box<dyn {}>", c.rust))
                .unwrap_or_else(|| "php_rt::Value".to_owned()),
            T::Obj(c) => self
                .class(c)
                .map(|c| c.rust.clone())
                .unwrap_or_else(|| "php_rt::Value".to_owned()),
            T::Opt(inner) => format!("Option<{}>", self.owned(inner)),
        }
    }

    /// The concrete classes that implement interface `fqn` (abstract ones left out).
    fn implementors(&self, fqn: &str) -> Vec<&ClassInfo> {
        self.classes
            .values()
            .filter(|k| {
                k.kind == CKind::Class && !k.is_abstract && k.implements.iter().any(|i| i == fqn)
            })
            .collect()
    }

    /// A generated interface conversion tries its concrete arms one by one.
    /// An inherited implementation, an enum or a class outside this generator
    /// can be a legal PHP input even when it has no arm.
    fn covers_interface(&self, interface: &str) -> bool {
        let Some(expected) = self.implementing_classes(interface) else {
            return false;
        };
        let arms = self.implementors(interface);
        !arms.is_empty()
            && arms.len() == expected.len()
            && arms.iter().all(|c| expected.contains(&c.fqn))
    }

    fn accepts_object_value(&self, class: &str) -> bool {
        if self.is_interface(class) {
            self.covers_interface(class)
        } else {
            !self.is_extended(class)
        }
    }

    /// The Rust type of a parameter of type `t`.
    fn param(&self, t: &T) -> String {
        match t {
            T::Obj(c) if self.is_interface(c) => format!(
                "{}dyn {}",
                if self.mutable(c) { "&mut " } else { "&" },
                self.class(c)
                    .map_or_else(|| "php_rt::PhpObject".to_owned(), |k| k.rust.clone())
            ),
            T::Obj(c) if self.is_enum(c) => self.owned(t),
            T::Obj(c) => format!(
                "{}{}",
                if self.mutable(c) { "&mut " } else { "&" },
                self.owned(t)
            ),
            T::Opt(inner) if matches!(**inner, T::Obj(ref c) if !self.is_enum(c)) => {
                format!("Option<{}>", self.param(inner))
            }
            other => self.owned(other),
        }
    }

    /// The tree's reference to class `fqn` (`php_ir`).
    pub(crate) fn cref(&self, fqn: &str) -> pi::ClassRef {
        match self.class(fqn) {
            Some(c) => pi::ClassRef {
                fqn: fqn.to_owned(),
                kind: match c.kind {
                    CKind::Class => pi::ClassKind::Class,
                    CKind::Interface => pi::ClassKind::Interface,
                    CKind::Enum => pi::ClassKind::Enum,
                },
                module: c.module.clone(),
                name: c.rust.clone(),
                mutable: self.mutable(fqn),
            },
            None => pi::ClassRef {
                fqn: fqn.to_owned(),
                kind: pi::ClassKind::Unknown,
                module: String::new(),
                name: String::new(),
                mutable: false,
            },
        }
    }

    /// A translated type as the tree's type (`php_ir`).
    pub(crate) fn ir_ty(&self, t: &T) -> pi::Ty {
        match t {
            T::Int => pi::Ty::Int,
            T::Float => pi::Ty::Float,
            T::Str => pi::Ty::Str,
            T::Bool => pi::Ty::Bool,
            T::Value => pi::Ty::Value,
            T::Null => pi::Ty::Null,
            T::Void => pi::Ty::Void,
            T::Never => pi::Ty::Never,
            T::Obj(c) => pi::Ty::Obj(self.cref(c)),
            T::Opt(inner) => pi::Ty::Opt(Box::new(self.ir_ty(inner))),
        }
    }
}

fn hint_type(
    hint: Option<&str>,
    nullable: bool,
    known: &BTreeSet<String>,
) -> std::result::Result<T, String> {
    let base = match hint {
        None => T::Value,
        Some(h) => match h.to_ascii_lowercase().as_str() {
            "int" => T::Int,
            "float" => T::Float,
            "string" => T::Str,
            "bool" | "true" | "false" => T::Bool,
            "array" | "mixed" | "iterable" | "null" => T::Value,
            "void" => T::Void,
            "never" => T::Never,
            _ if known.contains(h) => T::Obj(h.to_owned()),
            _ => return Err(h.to_owned()),
        },
    };
    Ok(if nullable {
        match base {
            T::Value | T::Void | T::Never | T::Null => base,
            other => T::Opt(Box::new(other)),
        }
    } else {
        base
    })
}

/// The docblock type of a `@var`, `@param $name` or `@return` tag.
fn doc_type(doc: Option<&str>, tag: &str, var: Option<&str>) -> Option<String> {
    let doc = doc?;
    let mut i = 0;
    while let Some(pos) = doc[i..].find(tag) {
        let start = i + pos + tag.len();
        i = start;
        let rest = doc[start..].trim_start();
        let mut depth = 0i32;
        let mut end = 0;
        for (j, c) in rest.char_indices() {
            match c {
                '<' | '{' | '(' => depth += 1,
                '>' | '}' | ')' => depth -= 1,
                c if c.is_whitespace() && depth <= 0 => {
                    end = j;
                    break;
                }
                _ => {}
            }
            end = j + c.len_utf8();
        }
        let ty = rest[..end].trim().to_owned();
        if let Some(var) = var {
            let after = rest[end..].trim_start();
            if !after.starts_with(&format!("${var}")) {
                continue;
            }
        }
        if !ty.is_empty() {
            return Some(ty);
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------------------------

/// Directories that hold units other generators (or the bridge) own.
const SKIP_DIRS: &[&str] = &[
    "Http",
    "Models",
    "Jobs",
    "Console",
    "Policies",
    "Providers",
    "Filament",
    "Livewire",
    "Events",
    "Listeners",
    "Mail",
    "Notifications",
    "Observers",
    "Exceptions",
    "View",
    "Broadcasting",
    "database",
    "resources",
    "routes",
    "config",
    "tests",
    "Tests",
    "vendor",
    "lang",
    "public",
];

fn walk(base: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(base.join(rel)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = format!("{rel}/{name}");
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                walk(base, &path, out);
            }
        } else if ft.is_file() && name.ends_with(".php") {
            out.push(path);
        }
    }
}

fn module_of(fqn: &str) -> String {
    let parts: Vec<&str> = fqn.split('\\').collect();
    let ns = &parts[..parts.len().saturating_sub(1)];
    let ns: Vec<&str> = match ns.first() {
        Some(&"App") => ns[1..].to_vec(),
        _ => ns.to_vec(),
    };
    if ns.is_empty() {
        "app".to_owned()
    } else {
        ns.iter()
            .map(|p| names::snake(p))
            .collect::<Vec<_>>()
            .join("_")
    }
}

// ---------------------------------------------------------------------------------------------
// Container singletons the service providers fill
// ---------------------------------------------------------------------------------------------

/// A call a provider makes on a container singleton: `$this->app->make(C::class)->m(..)`.
struct BootCall {
    provider: String,
    file: String,
    line: u32,
    method: String,
    args: Vec<php::Arg>,
    /// The provider's own methods, for `$this->x()` in the arguments.
    provider_class: String,
}

/// `$this->app->make(C::class)`, `app(C::class)`, `resolve(C::class)`: the class.
fn container_make(e: &Expr) -> Option<&str> {
    match e {
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } if method == "make" && args.len() == 1 => {
            let is_app = matches!(&**object, Expr::Prop { object: o, name, .. } if name == "app" && php::is_this(o))
                || matches!(&**object, Expr::Call(f, a) if f == "app" && a.is_empty());
            match (&args[0].value, is_app) {
                (Expr::ClassName(c), true) => Some(c.trim_start_matches('\\')),
                _ => None,
            }
        }
        Expr::Call(f, args) if (f == "app" || f == "resolve") && args.len() == 1 => {
            match &args[0].value {
                Expr::ClassName(c) => Some(c.trim_start_matches('\\')),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A class's method, from the class or the app classes it extends: (declaring class, file,
/// method).
fn method_in_chain(
    facts: &Facts,
    class: &str,
    method: &str,
) -> Option<(String, String, FunctionLike)> {
    let mut owner = class.to_owned();
    for _ in 0..8 {
        let (file, parsed) = facts.class(&owner)?;
        let c = parsed.class(&owner)?;
        if let Some(m) = c.method(method) {
            return Some((owner, file, m.clone()));
        }
        owner = c.extends.clone()?.trim_start_matches('\\').to_owned();
    }
    None
}

/// The calls a provider's `register()` or `boot()` makes on `target` (following
/// `parent::boot()` into the app's provider base classes), or `Err` when it names `target` in
/// a way that isn't such a call (its state can't be followed then).
fn provider_calls(
    facts: &Facts,
    provider: &str,
    from: &str,
    phase: &str,
    target: &str,
    out: &mut Vec<BootCall>,
    depth: usize,
) -> std::result::Result<(), String> {
    let found = method_in_chain(facts, from, phase);
    // A trait's method is the one PHP runs, before a parent's. What a package's class does is
    // never about one of the app's.
    let member = hooks::Member::Method(phase);
    if let Some(place) = hooks::find(facts, from, member, hooks::LARAVEL)
        .places()
        .iter()
        .find(|p| p.alias || found.as_ref().is_none_or(|(c, ..)| *c != p.class))
    {
        return Err(format!(
            "`{from}` takes its `{phase}()` from a trait ({}), which the generator doesn't follow",
            place.at
        ));
    }
    let Some((declaring, file, m)) = found else {
        return Ok(());
    };
    if depth > 8 {
        return Err(format!("`{declaring}::{phase}()` nests too deep"));
    }
    for st in &m.body {
        if let Stmt::Expr(line, e) = st {
            // `parent::boot()`: the base class's code, still for this provider.
            if let Expr::StaticCall {
                class,
                method,
                args,
            } = e
                && class.eq_ignore_ascii_case("parent")
                && method.eq_ignore_ascii_case(phase)
                && args.is_empty()
            {
                let Some((_, parsed)) = facts.class(&declaring) else {
                    continue;
                };
                let Some(parent) = parsed.class(&declaring).and_then(|c| c.extends.clone()) else {
                    continue;
                };
                let parent = parent.trim_start_matches('\\').to_owned();
                if parent.starts_with("Illuminate\\") {
                    continue;
                }
                provider_calls(facts, provider, &parent, phase, target, out, depth + 1)?;
                continue;
            }
            if let Expr::MethodCall {
                object,
                method,
                args,
                ..
            } = e
                && container_make(object) == Some(target)
            {
                out.push(BootCall {
                    provider: provider.to_owned(),
                    file: file.clone(),
                    line: *line,
                    method: method.clone(),
                    args: args.clone(),
                    provider_class: provider.to_owned(),
                });
                continue;
            }
            // Binding it (`singleton(C::class)`) doesn't change its state.
            if let Expr::MethodCall { method, args, .. } = e
                && matches!(method.as_str(), "singleton" | "bind" | "scoped")
                && matches!(args.first().map(|a| &a.value), Some(Expr::ClassName(c)) if c.trim_start_matches('\\') == target)
                && args.len() == 1
            {
                continue;
            }
        }
        let mut names_it = false;
        php::visit_stmt(st, &mut |x| {
            if matches!(x, Expr::ClassName(c) if c.trim_start_matches('\\') == target) {
                names_it = true;
            }
        });
        if names_it {
            return Err(format!(
                "`{declaring}::{phase}()` ({file}:{}) uses it in a way the generator doesn't follow",
                st.line()
            ));
        }
    }
    Ok(())
}

/// For each container singleton (`$this->app->singleton(C::class)`) of a translated class, the
/// code of `C::cognate_booted()`: a new `C`, then every call the app's service providers make on
/// it, in PHP's order (every loaded provider's `register()`, then every `boot()`, in the order
/// the app registered them, php-facts' `laravel.providers`). A singleton whose providers can't be
/// followed gets a gap instead.
fn boot_states(facts: &Facts, world: &World, binds: &BTreeMap<String, Vec<Binding>>) -> Boots {
    let mut code = BTreeMap::new();
    let mut reach: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut gaps: BTreeMap<String, Vec<Gap>> = BTreeMap::new();
    for (class, list) in binds {
        let Some(c) = world.class(class) else {
            continue;
        };
        if c.kind != CKind::Class
            || !list.iter().any(|b| {
                b.kind == "singleton"
                    && !b.closure
                    && b.concrete.as_deref().is_none_or(|x| x == class)
            })
        {
            continue;
        }
        let gap = |evidence: String| Gap {
            class: GapClass::NotYet,
            construct: "container singleton filled by service providers".to_owned(),
            location: Some(format!("{}:{}", c.file, c.line)),
            evidence,
            bridge: None,
        };
        let Some(providers) = &facts.providers else {
            gaps.entry(class.clone()).or_default().push(gap(
                "php-facts doesn't list the app's service providers (`laravel.providers`): rerun php-facts to follow what they put in it".to_owned(),
            ));
            continue;
        };
        let mut calls = Vec::new();
        let mut problem = None;
        for phase in ["register", "boot"] {
            for p in providers {
                if let Err(why) = provider_calls(facts, p, p, phase, class, &mut calls, 0) {
                    problem.get_or_insert(why);
                }
            }
        }
        if let Some(why) = problem {
            gaps.entry(class.clone()).or_default().push(gap(why));
            continue;
        }
        let mut t = Tr::new(world, c, None, CtxKind::Static);
        let ctor = Expr::New {
            class: class.clone(),
            args: Vec::new(),
        };
        let Some(mut new) = t.expr(&ctor) else {
            gaps.entry(class.clone())
                .or_default()
                .extend(t.gaps.clone());
            continue;
        };
        if !world.objects.changed.is_empty()
            && let Some(copy) = copies::provider(world, &mut new.node)
        {
            gaps.entry(class.clone())
                .or_default()
                .push(gap(format!("{}: {copy}", copies::GAP)));
            continue;
        }
        t.vars
            .insert("cognate_booted".to_owned(), T::Obj(class.clone()));
        t.declared.insert("cognate_booted".to_owned());
        let mut lines = Vec::new();
        let mut docs = Vec::new();
        let mut failed = false;
        for call in &calls {
            let node = Expr::MethodCall {
                object: Box::new(Expr::Var("cognate_booted".to_owned())),
                method: call.method.clone(),
                args: call.args.clone(),
                nullsafe: false,
            };
            // `$this->x()` in the arguments: the provider's own method returning one expression.
            let mut this_calls = Vec::new();
            php::visit_expr(&node, &mut |x| {
                if let Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                } = x
                    && php::is_this(object)
                    && args.is_empty()
                {
                    this_calls.push((x as *const Expr as usize, method.clone()));
                }
            });
            let mut deps = vec![format!("{class}::{}", call.method.to_ascii_lowercase())];
            let mut called = |e: &Expr| {
                php::visit_expr(e, &mut |x| match x {
                    Expr::StaticCall {
                        class: k, method, ..
                    } if world.classes.contains_key(k.trim_start_matches('\\')) => {
                        deps.push(format!(
                            "{}::{}",
                            k.trim_start_matches('\\'),
                            method.to_ascii_lowercase()
                        ));
                    }
                    Expr::New { class: k, .. }
                        if world.classes.contains_key(k.trim_start_matches('\\')) =>
                    {
                        deps.push(format!("{}::__construct", k.trim_start_matches('\\')));
                    }
                    _ => {}
                });
            };
            called(&node);
            for (addr, method) in this_calls {
                let ret =
                    method_in_chain(facts, &call.provider_class, &method).and_then(|(_, _, m)| {
                        match m.body.as_slice() {
                            [Stmt::Return(_, Some(r))] => Some(r.clone()),
                            _ => None,
                        }
                    });
                let Some(ret) = ret else {
                    t.gap(
                        call.line,
                        GapClass::NotYet,
                        "container singleton filled by service providers",
                        format!(
                            "`$this->{method}()` in {}:{} isn't a method returning one expression",
                            call.file, call.line
                        ),
                    );
                    failed = true;
                    break;
                };
                // Translated by itself; the call's argument is its value.
                called(&ret);
                match t.expr(&ret) {
                    Some(x) => {
                        t.overrides.insert(addr, x);
                    }
                    None => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                break;
            }
            reach.entry(class.clone()).or_default().extend(deps);
            t.line = call.line;
            match t.expr(&node) {
                Some(mut x) => {
                    if !world.objects.changed.is_empty()
                        && let Some(copy) = copies::provider(world, &mut x.node)
                    {
                        t.gap(call.line, GapClass::NotYet, copies::GAP, copy);
                        break;
                    }
                    lines.push(x.node);
                    docs.push((
                        call.provider.clone(),
                        call.file.clone(),
                        call.line,
                        call.method.clone(),
                    ));
                }
                None => {
                    failed = true;
                    break;
                }
            }
            t.overrides.clear();
        }
        let comparisons = identity::Comparisons::default();
        for expr in &mut lines {
            comparisons.expr(expr);
        }
        if let Some(reason) = comparisons.take_gap() {
            t.gap(t.line, GapClass::NotYet, reason, String::new());
        }
        if failed || !t.gaps.is_empty() {
            let mut gs = t.gaps.clone();
            if gs.is_empty() {
                gs.push(gap("a provider's call isn't translated".to_owned()));
            }
            gaps.entry(class.clone()).or_default().extend(gs);
            continue;
        }
        reach
            .entry(class.clone())
            .or_default()
            .push(format!("{class}::__construct"));
        code.insert(
            class.clone(),
            pi::Booted {
                class: world.cref(class),
                docs,
                new: new.node,
                calls: lines,
            },
        );
    }
    Boots { code, gaps, reach }
}

/// What [`boot_states`] gives: each singleton's `cognate_booted()`, the gaps of those that
/// can't be followed, and the methods each one's calls reach (checked once every class is
/// rendered: a call that reaches an untranslated method would answer `Cognate\NotTranslated`).
struct Boots {
    code: BTreeMap<String, pi::Booted>,
    gaps: BTreeMap<String, Vec<Gap>>,
    reach: BTreeMap<String, Vec<String>>,
}

/// What each member of the app's services runs (`php_ir::member_key`), for
/// [`fully_translated`] and for a target that can't print every member the analysis translates:
/// - the calls its PHP names: static calls, `new`, `$this->m()`, and calls on typed properties
///   and parameters;
/// - every call of its translated tree, whose receivers have the class the translator gave them:
///   a local, another call's result, another object's property, an enum's case;
/// - for an interface's method, that method of every class that may implement it. One no class
///   implements runs a member no class has;
/// - for a singleton the providers fill (`php_ir::BOOTED`), its constructor and their calls.
fn service_calls(
    world: &World,
    modules: &[ir::ServiceModule],
    boots: &BTreeMap<String, pi::Booted>,
    changed: &mut BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut calls = named_calls(world);
    for item in modules.iter().flat_map(|m| &m.items) {
        for (member, runs) in item.callees() {
            world.changed_receivers(&runs, changed);
            // A strict null check can now read a field directly. For these
            // getters, count the calls that survived translation. A second
            // use that actually returns the object still calls the getter.
            let callees = calls.entry(member).or_default();
            if !world.null_fields.is_empty() {
                callees.retain(|callee| !world.null_fields.contains_key(callee));
            }
            callees.extend(runs);
        }
    }
    let mut add = |member: String, runs: Vec<String>| {
        calls.entry(member).or_default().extend(runs);
    };
    for (interface, classes) in &world.service_implementors {
        debug_assert!(classes.iter().all(|c| world.is_instance_of(c, interface)));
        for method in world.classes[interface].methods.keys() {
            let runs = if classes.is_empty() {
                vec![key("?", method)]
            } else {
                classes.iter().map(|c| key(c, method)).collect()
            };
            add(key(interface, method), runs);
        }
    }
    for (class, code) in boots {
        let runs = code.callees();
        // Filling a singleton once doesn't change it after it is handed
        // out. Calls on other objects in the provider still matter.
        let mut during_setup = BTreeSet::new();
        world.changed_receivers(&runs, &mut during_setup);
        if during_setup.remove(class) {
            // Only the provider's outermost call fills the singleton.
            // An argument can change another instance of the very same
            // class, even by calling the same method.
            world.changed_receivers(&code.new.callees(), &mut during_setup);
            for call in &code.calls {
                if let K::MethodCall { args, .. } = &call.kind {
                    for arg in args {
                        world.changed_receivers(&arg.callees(), &mut during_setup);
                    }
                }
            }
        }
        changed.extend(during_setup);
        add(key(class, pi::BOOTED), runs);
    }
    calls
}

/// The concrete classes and enums that implement each of the app's interfaces, through one that
/// extends it too.
fn implementors(
    world: &World,
    parsed: &[(String, php::Class, bool)],
) -> BTreeMap<String, BTreeSet<String>> {
    let declared: BTreeMap<&str, &php::Class> =
        parsed.iter().map(|(_, c, _)| (c.fqn.as_str(), c)).collect();
    let mut out: BTreeMap<String, BTreeSet<String>> = world
        .classes
        .keys()
        .filter(|fqn| world.is_interface(fqn))
        .map(|fqn| (fqn.clone(), BTreeSet::new()))
        .collect();
    for c in world.classes.values() {
        if c.kind == CKind::Interface || c.is_abstract {
            continue;
        }
        let mut seen = BTreeSet::new();
        let of_enum = declared
            .get(c.fqn.as_str())
            .map(|c| c.enum_implements.iter());
        let mut next: Vec<&String> = c
            .implements
            .iter()
            .chain(of_enum.into_iter().flatten())
            .collect();
        while let Some(interface) = next.pop() {
            if seen.insert(interface) {
                next.extend(
                    declared
                        .get(interface.as_str())
                        .iter()
                        .flat_map(|i| &i.parents),
                );
                if let Some(classes) = out.get_mut(interface) {
                    classes.insert(c.fqn.clone());
                }
            }
        }
    }
    out
}

/// The calls each member's PHP names whose class it names too: static calls, `new`,
/// `$this->m()`, and calls on typed properties and parameters.
fn named_calls(world: &World) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (fqn, c) in &world.classes {
        for (lower, m) in &c.methods {
            let mut ds = BTreeSet::new();
            let resolve = |class: &str| -> String {
                match class.to_ascii_lowercase().as_str() {
                    "self" | "static" => fqn.clone(),
                    "parent" => c.extends.clone().unwrap_or_default(),
                    _ => class.trim_start_matches('\\').to_owned(),
                }
            };
            for st in &m.func.body {
                php::visit_stmt(st, &mut |e| match e {
                    Expr::StaticCall { class, method, .. } => {
                        let class = resolve(class);
                        if world.classes.contains_key(&class) {
                            ds.insert(key(&class, method));
                        }
                    }
                    Expr::New { class, .. } => {
                        let class = resolve(class);
                        if world.classes.contains_key(&class) {
                            ds.insert(key(&class, pi::CONSTRUCTOR));
                        }
                    }
                    Expr::MethodCall { object, method, .. } => {
                        let target = match &**object {
                            Expr::Var(v) if v == "this" => Some(fqn.clone()),
                            Expr::Var(v) => {
                                m.params
                                    .iter()
                                    .find(|p| &p.php == v)
                                    .and_then(|p| match &p.ty {
                                        T::Obj(x) => Some(x.clone()),
                                        T::Opt(inner) => match &**inner {
                                            T::Obj(x) => Some(x.clone()),
                                            _ => None,
                                        },
                                        _ => None,
                                    })
                            }
                            Expr::Prop {
                                object: o, name, ..
                            } if php::is_this(o) => c.prop(name).and_then(|p| match &p.ty {
                                T::Obj(x) => Some(x.clone()),
                                _ => None,
                            }),
                            _ => None,
                        };
                        if let Some(t) = target
                            && world.classes.contains_key(&t)
                            && !world.is_interface(&t)
                        {
                            ds.insert(key(&t, method));
                        }
                    }
                    _ => {}
                });
            }
            out.insert(key(fqn, lower), ds);
        }
    }
    out
}

/// The members translated in full with everything of the app's they run (`calls`), at any
/// depth: a fixpoint from the members whose own body is translated.
fn fully_translated(
    world: &World,
    catalog: &Catalog,
    calls: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    let mut ok: BTreeSet<String> = BTreeSet::new();
    for (fqn, c) in &world.classes {
        let Some(entry) = catalog.classes.get(fqn) else {
            continue;
        };
        if entry.constructor.as_ref().is_none_or(|m| m.translated) {
            ok.insert(key(fqn, pi::CONSTRUCTOR));
        }
        for lower in c.methods.keys().filter(|m| *m != pi::CONSTRUCTOR) {
            if entry.methods.get(lower).is_some_and(|x| x.translated) {
                ok.insert(key(fqn, lower));
            }
        }
    }
    closed(ok, calls)
}

/// The members of `ok` that run only members of `ok`, at any depth.
fn closed(
    mut ok: BTreeSet<String>,
    calls: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    loop {
        let before = ok.len();
        let drop: Vec<String> = ok
            .iter()
            .filter(|k| {
                calls
                    .get(*k)
                    .is_some_and(|ds| ds.iter().any(|d| !ok.contains(d)))
            })
            .cloned()
            .collect();
        for d in drop {
            ok.remove(&d);
        }
        if ok.len() == before {
            break;
        }
    }
    ok
}

/// Every class the app's own sources declare: `app/**` and `Modules/**`, the directories other
/// generators own included (vendor, tests and non-PHP trees aren't read).
fn app_classes(
    facts: &Facts,
    parsed: &[(String, php::Class, bool)],
) -> (BTreeSet<String>, objects::ObjectFacts) {
    let mut files = Vec::new();
    walk_all(&facts.app_dir, "app", &mut files);
    walk_all(&facts.app_dir, "Modules", &mut files);
    let sources: Vec<_> = files.iter().filter_map(|file| facts.parse(file)).collect();
    let classes = sources.iter().flat_map(|file| &file.classes);
    let names: BTreeSet<_> = classes.clone().map(|c| c.fqn.clone()).collect();
    let extra = parsed
        .iter()
        .map(|(_, c, _)| c)
        .filter(|c| !names.contains(&c.fqn));
    let objects = objects::ObjectFacts::collect(classes.chain(extra));
    (names, objects)
}

/// Every class the app's own sources declare, with its file: (class, file), sorted by class.
pub(crate) fn app_class_files(facts: &Facts) -> Vec<(String, String)> {
    let mut files = Vec::new();
    walk_all(&facts.app_dir, "app", &mut files);
    walk_all(&facts.app_dir, "Modules", &mut files);
    let mut out = Vec::new();
    for file in &files {
        if let Some(f) = facts.parse(file) {
            out.extend(f.classes.iter().map(|c| (c.fqn.clone(), file.clone())));
        }
    }
    out.sort();
    out
}

/// Each file of the app's own sources, and [`crate::written_list::writes_numbers`] of it.
fn writes_numbers(facts: &Facts) -> BTreeMap<String, bool> {
    let mut files = Vec::new();
    walk_all(&facts.app_dir, "app", &mut files);
    walk_all(&facts.app_dir, "Modules", &mut files);
    files
        .into_iter()
        .filter_map(|file| {
            let parsed = facts.parse(&file)?;
            Some((file, crate::written_list::writes_numbers(&parsed)))
        })
        .collect()
}

fn walk_all(base: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(base.join(rel)) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = format!("{rel}/{name}");
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if !matches!(name.as_str(), "vendor" | "tests" | "Tests" | "node_modules")
                && !name.starts_with('.')
            {
                walk_all(base, &path, out);
            }
        } else if ft.is_file() && name.ends_with(".php") {
            out.push(path);
        }
    }
}

/// Bindings from `app/Providers/*ServiceProvider.php`: `$this->app->singleton(X::class, ...)`.
fn bindings(facts: &Facts) -> BTreeMap<String, Vec<Binding>> {
    let mut out: BTreeMap<String, Vec<Binding>> = BTreeMap::new();
    for file in facts.php_files_in("app/Providers") {
        let Some(parsed) = facts.parse(&file) else {
            continue;
        };
        for class in &parsed.classes {
            for m in &class.methods {
                for s in &m.body {
                    php::visit_stmt(s, &mut |e| {
                        if let Expr::MethodCall { method, args, .. } = e {
                            let kind = method.to_ascii_lowercase();
                            if !matches!(kind.as_str(), "singleton" | "bind" | "scoped") {
                                return;
                            }
                            let Some(Expr::ClassName(abs)) = args.first().map(|a| &a.value) else {
                                return;
                            };
                            let (concrete, closure) = match args.get(1).map(|a| &a.value) {
                                Some(Expr::ClassName(c)) => (Some(c.clone()), false),
                                Some(Expr::Closure(_)) => (None, true),
                                _ => (None, false),
                            };
                            out.entry(abs.clone()).or_default().push(Binding {
                                kind,
                                concrete,
                                closure,
                                source: format!("{file}:{}", m.line),
                            });
                        }
                    });
                }
            }
        }
    }
    out
}

/// Translates the app's services. `owned` lists the classes other generators handle.
pub fn analyze(facts: &Facts, owned: &BTreeSet<String>) -> Output {
    let mut files = Vec::new();
    walk(&facts.app_dir, "app", &mut files);
    let modules_dir = facts.app_dir.join("Modules");
    if modules_dir.is_dir() {
        walk(&facts.app_dir, "Modules", &mut files);
    }
    let models: BTreeSet<String> = facts.models.iter().map(|m| m.class.clone()).collect();
    let mut parsed: Vec<(String, php::Class, bool)> = Vec::new();
    for file in &files {
        let Some(f) = facts.parse(file) else { continue };
        for c in &f.classes {
            if owned.contains(&c.fqn) || models.contains(&c.fqn) {
                continue;
            }
            if c.implements.iter().any(|i| i.ends_with("ShouldQueue")) {
                continue;
            }
            parsed.push((file.clone(), c.clone(), f.strict_types));
        }
    }
    let (app_classes, objects) = app_classes(facts, &parsed);
    let inheritance = flatten(&mut parsed);
    let known: BTreeSet<String> = parsed.iter().map(|(_, c, _)| c.fqn.clone()).collect();
    let mut taken_types = BTreeSet::new();
    let mut world = World {
        php_answers: facts.php_answers,
        objects,
        retained: BTreeMap::new(),
        null_fields: BTreeMap::new(),
        service_implementors: BTreeMap::new(),
        classes: BTreeMap::new(),
        models,
        app_classes: app_classes.clone(),
        booted: BTreeSet::new(),
        fully: BTreeSet::new(),
        known: BTreeSet::new(),
        bindings: BTreeMap::new(),
        rounding_gap: facts.php_range.rounding().err(),
        writes_numbers: writes_numbers(facts),
    };
    for (file, c, strict) in &parsed {
        let mut info = class_info(
            file,
            c,
            *strict,
            &known,
            &app_classes,
            &mut taken_types,
            &inheritance.inherited,
        );
        deny_attributes(facts, &mut info);
        world.classes.insert(c.fqn.clone(), info);
    }
    mutability(&mut world);

    world.service_implementors = implementors(&world, &parsed);
    world.bindings = bindings(facts);
    let mut changed = BTreeSet::new();
    let (mut out, mut boots) = render_services(facts, &world, &parsed, &mut changed);
    world.record_changes(changed);
    // Refusing a copy can only remove bodies. Keep the first pass's set
    // even if the only caller of a mutator is one of the refused bodies.
    if world.needs_copy_pass(&mut out.modules, &mut boots) {
        (out, boots) = render_services(facts, &world, &parsed, &mut BTreeSet::new());
    }
    finish_services(world, out, boots)
}

/// Translate against one set of object facts. A second pass, when needed,
/// can reuse the declarations, bindings and mutability analysis.
fn render_services(
    facts: &Facts,
    world: &World,
    parsed: &[(String, php::Class, bool)],
    changed: &mut BTreeSet<String>,
) -> (Output, Boots) {
    let boots = boot_states(facts, world, &world.bindings);
    let mut out = Output {
        modules: Vec::new(),
        units: Vec::new(),
        coverage: Coverage::default(),
        catalog: Catalog::default(),
        config_keys: BTreeSet::new(),
        calls: BTreeMap::new(),
    };
    for (_, c, _) in parsed {
        for m in &c.methods {
            for s in &m.body {
                php::visit_stmt(s, &mut |e| {
                    if let Expr::Call(name, args) = e
                        && name == "config"
                    {
                        match args.first().map(|a| &a.value) {
                            Some(Expr::Str(key)) => {
                                out.config_keys.insert(key.clone());
                            }
                            // `config("cache.stores.{$name}")`: every key under the literal
                            // prefix (generators v0.10), `cache.stores.*`.
                            Some(key) => out.config_keys.extend(crate::config::computed_key(key)),
                            None => {}
                        }
                    }
                });
            }
        }
    }
    let mut by_module: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (fqn, c) in &world.classes {
        by_module
            .entry(c.module.clone())
            .or_default()
            .push(fqn.clone());
    }
    for (module, classes) in by_module {
        let mut items = Vec::new();
        let mut php_classes = Vec::new();
        let mut member_counts = BTreeMap::new();
        for fqn in classes {
            let c = &world.classes[&fqn];
            php_classes.push(fqn.clone());
            let (item, mut unit, counts, entry, members) = render_class(world, c, &world.bindings);
            for (member, n) in members {
                member_counts.insert((fqn.clone(), member), n);
            }
            if let Some(gs) = boots.gaps.get(&fqn) {
                unit.gaps.extend(gs.iter().cloned());
                if unit.status == Status::Generated {
                    unit.status = Status::Partial;
                }
            }
            out.coverage.methods_total += counts.0;
            out.coverage.methods_translated += counts.1;
            out.coverage.expressions_total += counts.2;
            out.coverage.expressions_translated += counts.3;
            items.push(item);
            out.units.push(unit);
            out.catalog.classes.insert(fqn.clone(), entry);
        }
        out.modules.push(ir::ServiceModule {
            module,
            php_classes,
            items,
            booted: Vec::new(),
            member_counts,
        });
    }
    out.calls = service_calls(world, &out.modules, &boots.code, changed);
    (out, boots)
}

/// Resolve reachability only for the final translated bodies.
fn finish_services(mut world: World, mut out: Output, states: Boots) -> Output {
    let Boots {
        code: boots,
        reach: boot_reach,
        ..
    } = states;
    world.fully = fully_translated(&world, &out.catalog, &out.calls);
    let mut known = world.fully.clone();
    for (interface, class) in &world.classes {
        if class.kind == CKind::Interface {
            for method in class.methods.keys() {
                known.remove(&key(interface, method));
            }
        }
    }
    world.known = closed(known, &out.calls);
    // The booted singletons whose providers' calls reach only translated methods.
    for (class, code) in &boots {
        let named = boot_reach.get(class).map_or(&[][..], Vec::as_slice);
        let typed = code.callees();
        let missing: Vec<&String> = named
            .iter()
            .chain(typed.iter().filter(|k| !named.contains(k)))
            .filter(|k| !world.fully.contains(*k))
            .collect();
        if !missing.is_empty() {
            if let Some(u) = out
                .units
                .iter_mut()
                .find(|u| u.id == format!("service:{class}"))
            {
                u.gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "container singleton filled by service providers".to_owned(),
                    location: u.source.clone(),
                    evidence: format!(
                        "a provider's call reaches a method that isn't translated in full: {}",
                        missing
                            .iter()
                            .map(|k| format!("`{k}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    bridge: None,
                });
                if u.status == Status::Generated {
                    u.status = Status::Partial;
                }
            }
            continue;
        }
        if let Some(m) = out
            .modules
            .iter_mut()
            .find(|m| m.php_classes.contains(class))
        {
            m.booted.push(code.clone());
        }
        if let Some(entry) = out.catalog.classes.get_mut(class) {
            entry.booted = true;
        }
        world.booted.insert(class.clone());
    }
    out.catalog.world = Some(std::rc::Rc::new(world));
    out
}

/// Class inheritance among the app's service classes (generators v0.10), as PHP resolves it:
/// a class that extends another of them gets what its ancestors declare and it doesn't (their
/// properties first, in PHP's property order, then constants, methods and interfaces), nearest
/// ancestor first. An inherited method keeps its declaring class (`self::` names it) and file;
/// `$this->m()` in it reaches the subclass's `m`, as PHP's late binding does. An ancestor that
/// isn't one of the app's service classes stays the class's parent (its gap remains).
#[derive(Debug, Default)]
struct Inheritance {
    /// (class, method lower-cased) -> (declaring class, its file), for inherited methods.
    inherited: BTreeMap<(String, String), (String, String)>,
}

fn flatten(parsed: &mut [(String, php::Class, bool)]) -> Inheritance {
    let index: BTreeMap<String, (String, php::Class)> = parsed
        .iter()
        .map(|(f, c, _)| (c.fqn.clone(), (f.clone(), c.clone())))
        .collect();
    let mut out = Inheritance::default();
    for (_, c, _) in parsed.iter_mut() {
        if c.kind != ClassKind::Class {
            continue;
        }
        let mut chain: Vec<(String, String, php::Class)> = Vec::new();
        let mut next = c.extends.clone();
        while let Some(p) = next {
            let p = p.trim_start_matches('\\').to_owned();
            let Some((file, parent)) = index.get(&p) else {
                break;
            };
            if parent.kind != ClassKind::Class
                || chain.iter().any(|(x, _, _)| *x == p)
                || chain.len() >= 8
            {
                break;
            }
            next = parent.extends.clone();
            chain.push((p, file.clone(), parent.clone()));
        }
        let Some((_, _, top)) = chain.last() else {
            continue;
        };
        let top_extends = top.extends.clone();
        let mut props: Vec<php::Property> = Vec::new();
        let own_promoted: Vec<String> = c
            .method("__construct")
            .map(|m| {
                m.params
                    .iter()
                    .filter(|p| p.promoted.is_some())
                    .map(|p| p.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        // A class without a constructor of its own inherits the nearest ancestor's (copied below
        // with the other methods): its promoted parameters are that copy's, not properties to add
        // (v0.11; adding them too declared each field twice).
        let inherited_ctor = if c.method("__construct").is_none() {
            chain
                .iter()
                .find(|(_, _, a)| a.method("__construct").is_some())
                .map(|(fqn, _, _)| fqn.clone())
        } else {
            None
        };
        for (anc, _, a) in chain.iter().rev() {
            if inherited_ctor.as_deref() == Some(anc.as_str()) {
                for p in &a.properties {
                    if c.property(&p.name).is_none()
                        && !own_promoted.contains(&p.name)
                        && !props.iter().any(|x| x.name == p.name)
                    {
                        props.push(p.clone());
                    }
                }
                continue;
            }
            let promoted = a.method("__construct").map(|m| {
                m.params
                    .iter()
                    .filter_map(|p| {
                        let vis = p.promoted?;
                        Some(php::Property {
                            name: p.name.clone(),
                            is_static: false,
                            default: None,
                            hint: p.hint.clone(),
                            nullable: p.nullable,
                            readonly: p.readonly,
                            visibility: vis,
                            doc: p.doc.clone(),
                            line: m.line,
                            attributes: p.attributes.clone(),
                        })
                    })
                    .collect::<Vec<_>>()
            });
            for p in a.properties.iter().chain(promoted.iter().flatten()) {
                if c.property(&p.name).is_none()
                    && !own_promoted.contains(&p.name)
                    && !props.iter().any(|x| x.name == p.name)
                {
                    props.push(p.clone());
                }
            }
        }
        props.append(&mut c.properties);
        c.properties = props;
        for (anc, file, a) in &chain {
            for (n, v) in &a.constants {
                if !c.constants.iter().any(|(x, _)| x == n) {
                    c.constants.push((n.clone(), v.clone()));
                    if a.hidden_constants.contains(n) {
                        c.hidden_constants.push(n.clone());
                    }
                }
            }
            for m in &a.methods {
                if c.methods
                    .iter()
                    .any(|x| x.name.eq_ignore_ascii_case(&m.name))
                {
                    continue;
                }
                c.methods.push(m.clone());
                out.inherited.insert(
                    (c.fqn.clone(), m.name.to_ascii_lowercase()),
                    (anc.clone(), file.clone()),
                );
            }
            for i in &a.implements {
                if !c.implements.contains(i) {
                    c.implements.push(i.clone());
                }
            }
            for t in &a.traits {
                if !c.traits.contains(t) {
                    c.traits.push(t.clone());
                }
            }
        }
        parent_calls(c, &chain, &mut out);
        c.extends = top_extends;
    }
    out
}

/// `parent::m(..)` in an instance method (generators v0.11): PHP calls the `m` of the nearest
/// class above the method's declaring class that has one, without late binding. That method
/// is copied into the class under its own name (`cognateParent_<Class>_<m>`, its declaring class
/// and file kept, its own `parent::` calls resolved the same way from there) and the call becomes
/// `$this->cognateParent_<Class>_<m>(..)`; `$this->x()` inside the copy still reaches the
/// subclass's `x`, as in PHP. Constructors (composed elsewhere) and static calls aren't followed.
fn parent_calls(c: &mut php::Class, chain: &[(String, String, php::Class)], out: &mut Inheritance) {
    // The index in `chain` above which a method's `parent::` calls look: its own class looks
    // from 0 (the parent), a method inherited from `chain[k]` from `k + 1`.
    let start_of = |out: &Inheritance, fqn: &str, method: &str| -> usize {
        match out
            .inherited
            .get(&(fqn.to_owned(), method.to_ascii_lowercase()))
        {
            Some((anc, _)) => chain
                .iter()
                .position(|(x, _, _)| x == anc)
                .map_or(chain.len(), |k| k + 1),
            None => 0,
        }
    };
    let mut queue: Vec<(usize, usize)> = (0..c.methods.len())
        .map(|i| (i, start_of(out, &c.fqn, &c.methods[i].name)))
        .collect();
    while let Some((i, start)) = queue.pop() {
        if c.methods[i].is_static {
            continue;
        }
        let mut body = std::mem::take(&mut c.methods[i].body);
        let mut added: Vec<(String, String, usize)> = Vec::new();
        for st in &mut body {
            php::rewrite_stmt(st, &mut |e| {
                let Expr::StaticCall {
                    class,
                    method,
                    args,
                } = e
                else {
                    return;
                };
                if !class.eq_ignore_ascii_case("parent")
                    || method.eq_ignore_ascii_case("__construct")
                {
                    return;
                }
                let Some(j) = (start..chain.len()).find(|&j| {
                    chain[j]
                        .2
                        .method(method)
                        .is_some_and(|m| !m.is_static && !m.is_abstract)
                }) else {
                    return;
                };
                let target = method.clone();
                let name = format!("cognateParent_{}_{}", names::basename(&chain[j].0), target);
                *e = Expr::MethodCall {
                    object: Box::new(Expr::Var("this".to_owned())),
                    method: name.clone(),
                    args: std::mem::take(args),
                    nullsafe: false,
                };
                if !added.iter().any(|(n, _, _)| *n == name) {
                    added.push((name, target, j));
                }
            });
        }
        c.methods[i].body = body;
        for (name, target, j) in added {
            if c.methods.iter().any(|m| m.name == name) {
                continue;
            }
            let (anc, file, a) = &chain[j];
            let Some(m) = a.method(&target) else {
                continue;
            };
            let mut copy = m.clone();
            copy.name = name.clone();
            c.methods.push(copy);
            out.inherited.insert(
                (c.fqn.clone(), name.to_ascii_lowercase()),
                (anc.clone(), file.clone()),
            );
            queue.push((c.methods.len() - 1, j + 1));
        }
    }
}

fn class_info(
    file: &str,
    c: &php::Class,
    strict: bool,
    known: &BTreeSet<String>,
    app_classes: &BTreeSet<String>,
    taken: &mut BTreeSet<String>,
    inherited: &BTreeMap<(String, String), (String, String)>,
) -> ClassInfo {
    let kind = match c.kind {
        ClassKind::Interface => CKind::Interface,
        ClassKind::Enum => CKind::Enum,
        _ => CKind::Class,
    };
    let mut gaps = Vec::new();
    let loc = |line: u32| Some(format!("{file}:{line}"));
    if c.kind == ClassKind::Trait {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "trait".to_owned(),
            location: loc(c.line),
            evidence: "traits are copied into the classes that use them; the classes are translated, the trait alone isn't".to_owned(),
            bridge: None,
        });
    }
    if let Some(parent) = &c.extends {
        let (class, evidence) = if known.contains(parent) {
            (
                GapClass::NotYet,
                format!("extends the app class `{parent}`: inheritance isn't translated yet"),
            )
        } else if parent.starts_with("Illuminate\\") {
            (
                GapClass::NotYet,
                format!("extends the framework class `{parent}`"),
            )
        } else if app_classes.contains(parent) {
            (
                GapClass::NotYet,
                format!(
                    "extends the app class `{parent}`, which another generator owns (it isn't translated as a service): inheritance isn't translated yet"
                ),
            )
        } else {
            (
                GapClass::ThirdParty,
                format!("extends `{parent}`, which isn't the app's"),
            )
        };
        gaps.push(Gap {
            class,
            construct: "class inheritance".to_owned(),
            location: loc(c.line),
            evidence,
            bridge: None,
        });
    }
    if !c.traits.is_empty() {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "class using a trait".to_owned(),
            location: loc(c.line),
            evidence: c.traits.join(", "),
            bridge: None,
        });
    }
    let mut props = Vec::new();
    // Declaration order: properties declared before the constructor, the promoted parameters,
    // then the rest (PHP's property table order).
    let ctor = c.method("__construct");
    let ctor_line = ctor.map_or(u32::MAX, |m| m.line);
    let mut promoted_done = false;
    let push_promoted = |props: &mut Vec<PropInfo>, gaps: &mut Vec<Gap>| {
        if let Some(ctor) = ctor {
            for p in &ctor.params {
                let Some(vis) = p.promoted else { continue };
                let ty = match hint_type(p.hint.as_deref(), p.nullable, known) {
                    Ok(t) => t,
                    Err(h) => {
                        gaps.push(type_gap(&h, file, ctor.line));
                        T::Value
                    }
                };
                props.push(PropInfo {
                    php: p.name.clone(),
                    rust: names::ident(&p.name),
                    hint: p.hint.clone(),
                    ty,
                    public: vis == Visibility::Public,
                    default: None,
                    promoted: true,
                });
            }
        }
    };
    for p in &c.properties {
        if p.is_static {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "static property".to_owned(),
                location: loc(p.line),
                evidence: format!("`${}`: shared mutable state", p.name),
                bridge: None,
            });
            continue;
        }
        if !promoted_done && p.line > ctor_line {
            push_promoted(&mut props, &mut gaps);
            promoted_done = true;
        }
        let ty = match hint_type(p.hint.as_deref(), p.nullable, known) {
            Ok(t) => t,
            Err(h) => {
                gaps.push(type_gap(&h, file, p.line));
                T::Value
            }
        };
        props.push(PropInfo {
            php: p.name.clone(),
            rust: names::ident(&p.name),
            hint: p.hint.clone(),
            ty,
            public: p.visibility == Visibility::Public,
            default: p.default.clone(),
            promoted: false,
        });
    }
    if !promoted_done {
        push_promoted(&mut props, &mut gaps);
    }
    let mut methods = BTreeMap::new();
    let mut taken_methods = BTreeSet::new();
    for m in &c.methods {
        let mut sig_gap = None;
        let mut params = Vec::new();
        let file = inherited
            .get(&(c.fqn.clone(), m.name.to_ascii_lowercase()))
            .map_or(file, |(_, f)| f.as_str());
        let loc = |line: u32| Some(format!("{file}:{line}"));
        for p in &m.params {
            let ty = match hint_type(p.hint.as_deref(), p.nullable, known) {
                Ok(t) => t,
                Err(h) => {
                    sig_gap.get_or_insert(type_gap(&h, file, m.line));
                    T::Value
                }
            };
            if p.variadic || p.by_ref {
                sig_gap.get_or_insert(Gap {
                    class: GapClass::NotYet,
                    construct: if p.variadic {
                        "variadic parameter"
                    } else {
                        "by-reference parameter"
                    }
                    .to_owned(),
                    location: loc(m.line),
                    evidence: format!("`${}`", p.name),
                    bridge: None,
                });
            }
            let doc = p
                .doc
                .as_deref()
                .and_then(|d| doc_type(Some(d), "@var", None))
                .or_else(|| doc_type(m.doc.as_deref(), "@param", Some(&p.name)));
            params.push(ParamInfo {
                php: p.name.clone(),
                rust: names::ident(&p.name),
                ty,
                default: p.default.clone(),
                doc,
            });
        }
        let ret = if m.name.eq_ignore_ascii_case("__construct") {
            T::Void
        } else {
            let (h, nullable) = match m.returns.as_deref() {
                Some(r) => match r.strip_prefix('?') {
                    Some(inner) => (Some(inner), true),
                    None => (Some(r), false),
                },
                None => (None, false),
            };
            match hint_type(h, nullable, known) {
                Ok(t) => t,
                Err(h) => {
                    sig_gap.get_or_insert(type_gap(&h, file, m.line));
                    T::Value
                }
            }
        };
        if m.name.starts_with("__") && !m.name.eq_ignore_ascii_case("__construct") {
            sig_gap.get_or_insert(Gap {
                class: GapClass::Dynamic,
                construct: "magic method".to_owned(),
                location: loc(m.line),
                evidence: format!("`{}()`", m.name),
                bridge: None,
            });
        }
        let rust = if m.name.eq_ignore_ascii_case("__construct") {
            "new".to_owned()
        } else {
            names::unique(names::ident(&m.name), &mut taken_methods)
        };
        methods.insert(
            m.name.to_ascii_lowercase(),
            MethodInfo {
                php: m.name.clone(),
                rust,
                is_static: m.is_static,
                public: m.visibility == Visibility::Public,
                params,
                ret,
                mut_self: false,
                func: m.clone(),
                sig_gap,
                declared: inherited
                    .get(&(c.fqn.clone(), m.name.to_ascii_lowercase()))
                    .cloned(),
            },
        );
    }
    let mut consts = Vec::new();
    for (name, value) in &c.constants {
        consts.push((
            name.clone(),
            value.clone(),
            !c.hidden_constants.contains(name),
        ));
    }
    ClassInfo {
        fqn: c.fqn.clone(),
        file: file.to_owned(),
        line: c.line,
        kind,
        rust: unique_type(names::type_name(names::basename(&c.fqn)), taken),
        module: module_of(&c.fqn),
        strict,
        props,
        consts,
        methods,
        implements: c.implements.clone(),
        extends: c.extends.clone(),
        cases: c.cases.clone(),
        backing: c.backing.clone(),
        gaps,
        doc: c.doc.clone(),
        is_abstract: c.modifiers.iter().any(|m| m == "abstract"),
    }
}

/// What a condition proves about nullable variables: (non-null when it's true, non-null when
/// it's false). `$x === null`, `null === $x`, `is_null($x)`, their negations, and `&&` / `||`
/// of them.
fn null_checks(cond: &Expr) -> (BTreeSet<String>, BTreeSet<String>) {
    let var_null = |l: &Expr, r: &Expr| match (l, r) {
        (Expr::Var(v), Expr::Null) | (Expr::Null, Expr::Var(v)) if v != "this" => Some(v.clone()),
        _ => None,
    };
    match cond {
        Expr::Binary(BinOp::Identical, l, r) => match var_null(l, r) {
            Some(v) => (BTreeSet::new(), BTreeSet::from([v])),
            None => Default::default(),
        },
        Expr::Binary(BinOp::NotIdentical, l, r) => match var_null(l, r) {
            Some(v) => (BTreeSet::from([v]), BTreeSet::new()),
            None => Default::default(),
        },
        Expr::Call(f, args) if f.eq_ignore_ascii_case("is_null") && args.len() == 1 => {
            match &args[0].value {
                Expr::Var(v) if v != "this" => (BTreeSet::new(), BTreeSet::from([v.clone()])),
                _ => Default::default(),
            }
        }
        Expr::Unary(UnOp::Not, inner) => {
            let (t, f) = null_checks(inner);
            (f, t)
        }
        // `a && b` true: both true; `a || b` false: both false.
        Expr::Binary(BinOp::And, l, r) => {
            let (lt, _) = null_checks(l);
            let (rt, _) = null_checks(r);
            (lt.union(&rt).cloned().collect(), BTreeSet::new())
        }
        Expr::Binary(BinOp::Or, l, r) => {
            let (_, lf) = null_checks(l);
            let (_, rf) = null_checks(r);
            (BTreeSet::new(), lf.union(&rf).cloned().collect())
        }
        _ => Default::default(),
    }
}

/// Whether a block never falls through: it ends with `return`, `throw`, `break`, `continue`,
/// or an `if` none of whose branches falls through.
fn diverges(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_)) => true,
        Some(Stmt::Expr(_, Expr::Throw(_))) => true,
        Some(Stmt::If {
            branches,
            otherwise: Some(o),
            ..
        }) => branches.iter().all(|(_, b)| diverges(b)) && diverges(o),
        _ => false,
    }
}

/// The variables a block assigns (anywhere in it).
fn assigned_vars(body: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, .. } = e
                && let Expr::Var(v) = &**target
            {
                out.insert(v.clone());
            }
        });
    }
    out
}

/// `Name`, or `Name2`, `Name3`, ... when taken (UpperCamelCase stays valid).
fn unique_type(name: String, taken: &mut BTreeSet<String>) -> String {
    if taken.insert(name.clone()) {
        return name;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name}{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn type_gap(hint: &str, file: &str, line: u32) -> Gap {
    let (class, evidence) = if hint.starts_with("Illuminate\\") || hint.starts_with("Carbon\\") {
        (
            GapClass::NotYet,
            format!("`{hint}`: a framework type in a service signature"),
        )
    } else if hint.starts_with("App\\") || hint.starts_with("Modules\\") {
        (
            GapClass::NotYet,
            format!(
                "`{hint}`: an app class that isn't translated as a service (a model or another unit)"
            ),
        )
    } else if hint.contains('\\') {
        (GapClass::ThirdParty, format!("`{hint}` isn't the app's"))
    } else {
        (GapClass::NotYet, format!("`{hint}`"))
    };
    Gap {
        class,
        construct: "parameter or return type".to_owned(),
        location: Some(format!("{file}:{line}")),
        evidence,
        bridge: None,
    }
}

/// Which methods take `&mut self`: they write `$this->x`, call a `&mut` method on `$this` or
/// on an object field, or implement (or declare) an interface method that is `&mut` somewhere.
fn mutability(world: &mut World) {
    loop {
        let mut changes: Vec<(String, String)> = Vec::new();
        for (fqn, c) in &world.classes {
            for (key, m) in &c.methods {
                if m.mut_self || m.is_static || key == "__construct" {
                    continue;
                }
                let mut hit = false;
                for s in &m.func.body {
                    stmt_mutates(world, c, s, &mut hit);
                }
                if hit {
                    changes.push((fqn.clone(), key.clone()));
                }
            }
            for iface in &c.implements {
                if let Some(i) = world.class(iface) {
                    for (key, im) in &i.methods {
                        if let Some(m) = c.methods.get(key) {
                            if im.mut_self && !m.mut_self {
                                changes.push((fqn.clone(), key.clone()));
                            }
                            if m.mut_self && !im.mut_self {
                                changes.push((iface.clone(), key.clone()));
                            }
                        }
                    }
                }
            }
        }
        if changes.is_empty() {
            return;
        }
        for (fqn, key) in changes {
            if let Some(m) = world
                .classes
                .get_mut(&fqn)
                .and_then(|c| c.methods.get_mut(&key))
            {
                m.mut_self = true;
            }
        }
    }
}

fn this_prop(e: &Expr) -> Option<&str> {
    match e {
        Expr::Prop { object, name, .. } if php::is_this(object) => Some(name),
        Expr::Index(base, _) => this_prop(base),
        _ => None,
    }
}

/// Follow object properties all the way back to the binding Rust borrows.
fn object_root(mut e: &Expr) -> Option<&str> {
    while let Expr::Prop { object, .. } = e {
        e = object;
    }
    match e {
        Expr::Var(name) => Some(name),
        _ => None,
    }
}

/// The type of `$this` or an object reached through its fields.
fn this_object<'a>(world: &'a World, c: &'a ClassInfo, e: &Expr) -> Option<&'a ClassInfo> {
    if php::is_this(e) {
        return Some(c);
    }
    let Expr::Prop { object, name, .. } = e else {
        return None;
    };
    let T::Obj(class) = &this_object(world, c, object)?.prop(name)?.ty else {
        return None;
    };
    world.class(class)
}

fn stmt_mutates(world: &World, c: &ClassInfo, s: &Stmt, hit: &mut bool) {
    let lends_field =
        |a: &php::Arg| this_object(world, c, &a.value).is_some_and(|k| world.mutable(&k.fqn));
    php::visit_stmt(s, &mut |e| match e {
        Expr::Assign { target, .. } => {
            if this_prop(target).is_some() {
                *hit = true;
            }
            if let Expr::Array(items) = &**target
                && items.iter().any(|i| this_prop(&i.value).is_some())
            {
                *hit = true;
            }
        }
        Expr::Unary(UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec, inner) => {
            if this_prop(inner).is_some() {
                *hit = true;
            }
        }
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } => {
            if this_object(world, c, object)
                .and_then(|k| k.method(method))
                .is_some_and(|m| m.mut_self)
                || args.iter().any(lends_field)
            {
                *hit = true;
            }
        }
        Expr::StaticCall { args, .. } | Expr::New { args, .. } => {
            *hit |= args.iter().any(lends_field);
        }
        _ => {}
    });
}

// ---------------------------------------------------------------------------------------------
// Rendering a class
// ---------------------------------------------------------------------------------------------

/// A scalar constant's literal and whether PHP writes it negated; `None` for other constants.
fn const_scalar(e: &Expr) -> Option<(pi::ScalarLit, bool)> {
    Some(match e {
        Expr::Int(i) => (pi::ScalarLit::Int(*i), false),
        Expr::Float(f) => (pi::ScalarLit::Float(*f), false),
        Expr::Bool(b) => (pi::ScalarLit::Bool(*b), false),
        Expr::Str(s) => (pi::ScalarLit::Str(s.clone()), false),
        Expr::Unary(UnOp::Neg, inner) => match &**inner {
            Expr::Int(i) => (pi::ScalarLit::Int(*i), true),
            Expr::Float(f) => (pi::ScalarLit::Float(*f), true),
            _ => return None,
        },
        _ => return None,
    })
}

type Counts = (usize, usize, usize, usize);

/// One member's counts (`n`: expressions, expressions translated; `full`: translated in full),
/// added to its class's and kept as its own.
fn add_member(
    counts: &mut Counts,
    members: &mut Vec<(String, Counts)>,
    member: &str,
    n: (usize, usize),
    full: bool,
) {
    let own = (1, usize::from(full), n.0, n.1);
    counts.0 += own.0;
    counts.1 += own.1;
    counts.2 += own.2;
    counts.3 += own.3;
    members.push((member.to_owned(), own));
}

/// Default-deny (`attributes::unread_in_chain`): a class that carries an attribute the
/// generator doesn't read has every method, its constructor included, fail with
/// `Cognate\NotTranslated`, which a call of one answers as an untranslated method; the
/// class's gaps name each attribute.
fn deny_attributes(facts: &Facts, info: &mut ClassInfo) {
    let unread = crate::attributes::unread_in_chain(facts, &info.fqn, crate::attributes::ALLOWED);
    if unread.is_empty() {
        return;
    }
    let location = format!("{}:{}", info.file, info.line);
    let method_gap = Gap {
        class: GapClass::NotYet,
        construct: "method of a class with an attribute the generator doesn't read".to_owned(),
        location: Some(location.clone()),
        evidence: format!("`{}` (the class's gaps name it)", info.fqn),
        bridge: None,
    };
    for m in info.methods.values_mut() {
        m.sig_gap.get_or_insert_with(|| method_gap.clone());
    }
    info.gaps
        .extend(crate::attributes::gaps(&unread, &location));
}

fn render_class(
    world: &World,
    c: &ClassInfo,
    binds: &BTreeMap<String, Vec<Binding>>,
) -> (
    pi::ClassItem,
    Unit,
    Counts,
    CatalogClass,
    Vec<(String, Counts)>,
) {
    let mut gaps = c.gaps.clone();
    let mut counts: Counts = (0, 0, 0, 0);
    // Each member's own counts (`counts` is their sum).
    let mut members: Vec<(String, Counts)> = Vec::new();
    let mut catalog = CatalogClass {
        class: world.cref(&c.fqn),
        kind: match c.kind {
            CKind::Class => "class",
            CKind::Interface => "interface",
            CKind::Enum => "enum",
        }
        .to_owned(),
        mutable: world.mutable(&c.fqn),
        constructor: None,
        bindings: binds.get(&c.fqn).cloned().unwrap_or_default(),
        methods: BTreeMap::new(),
        constants: BTreeMap::new(),
        properties: BTreeMap::new(),
        booted: false,
    };
    let body = match c.kind {
        CKind::Interface => pi::ClassBody::Trait(render_trait(world, c, &mut catalog, &mut gaps)),
        CKind::Enum => pi::ClassBody::Enum(render_enum(
            world,
            c,
            &mut catalog,
            &mut gaps,
            &mut counts,
            &mut members,
        )),
        CKind::Class => pi::ClassBody::Struct(Box::new(render_struct(
            world,
            c,
            &mut catalog,
            &mut gaps,
            &mut counts,
            &mut members,
        ))),
    };
    let status = if gaps.is_empty() {
        Status::Generated
    } else {
        Status::Partial
    };
    let mut unit = Unit::new(Kind::Service, format!("service:{}", c.fqn), status)
        .file(format!("src/services/{}.rs", c.module))
        .source(Some(format!("{}:{}", c.file, c.line)))
        .detail("methods", counts.0)
        .detail("methods_translated", counts.1)
        .detail("expressions", counts.2)
        .detail("expressions_translated", counts.3);
    if !gaps.is_empty() {
        unit = unit.reason("methods whose body isn't translated fail with Cognate\\NotTranslated");
    }
    unit.gaps = gaps;
    let item = pi::ClassItem {
        class: world.cref(&c.fqn),
        file: c.file.clone(),
        line: c.line,
        doc: c.doc.clone(),
        strict: c.strict,
        body,
    };
    (item, unit, counts, catalog, members)
}

fn render_trait(
    world: &World,
    c: &ClassInfo,
    catalog: &mut CatalogClass,
    gaps: &mut Vec<Gap>,
) -> pi::TraitItem {
    let mut methods = Vec::new();
    for m in c.methods.values() {
        if m.is_static {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "static method in an interface".to_owned(),
                location: Some(format!("{}:{}", c.file, m.func.line)),
                evidence: format!("`{}()`", m.php),
                bridge: None,
            });
            continue;
        }
        let (sig, entry) = signature(world, m);
        methods.push((member_of(m), sig));
        catalog.methods.insert(m.php.to_ascii_lowercase(), entry);
    }
    // The driver's conversion of an untyped value into the trait object, over these classes.
    let implementors = world
        .implementors(&c.fqn)
        .iter()
        .map(|k| world.cref(&k.fqn))
        .collect();
    pi::TraitItem {
        methods,
        implementors,
    }
}

/// A method's signature and its catalog entry.
fn signature(world: &World, m: &MethodInfo) -> (pi::Signature, CatalogMethod) {
    let mut params = Vec::new();
    let mut cat_params = Vec::new();
    let receiver = if m.is_static {
        pi::Receiver::Static
    } else if m.mut_self {
        pi::Receiver::Mut
    } else {
        pi::Receiver::Ref
    };
    for p in &m.params {
        params.push(pi::Param {
            var: p.php.clone(),
            ty: world.ir_ty(&p.ty),
            reassigned: false,
        });
        cat_params.push(CatalogParam {
            php: p.php.clone(),
            ty: world.ir_ty(&p.ty),
            shown: world.param(&p.ty),
            default: p.default.as_ref().and_then(default_lit),
            doc_type: p.doc.clone(),
        });
    }
    (
        pi::Signature {
            receiver,
            params,
            ret: world.ir_ty(&m.ret),
        },
        CatalogMethod {
            php: m.php.clone(),
            rust: m.rust.clone(),
            receiver: match receiver {
                pi::Receiver::Static => "static",
                pi::Receiver::Mut => "mut",
                pi::Receiver::Ref => "ref",
            }
            .to_owned(),
            params: cat_params,
            ret: world.ir_ty(&m.ret),
            ret_shown: world.owned(&m.ret),
            translated: m.sig_gap.is_none(),
        },
    )
}

/// A literal default, for the catalog.
fn default_lit(e: &Expr) -> Option<pi::DefaultLit> {
    Some(match e {
        Expr::Int(i) => pi::DefaultLit::Int(*i),
        Expr::Float(f) => pi::DefaultLit::Float(*f),
        Expr::Bool(b) => pi::DefaultLit::Bool(*b),
        Expr::Null => pi::DefaultLit::Null,
        Expr::Str(s) => pi::DefaultLit::Str(s.clone()),
        Expr::Array(items) if items.is_empty() => pi::DefaultLit::EmptyArray,
        _ => return None,
    })
}

fn render_enum(
    world: &World,
    c: &ClassInfo,
    catalog: &mut CatalogClass,
    gaps: &mut Vec<Gap>,
    counts: &mut Counts,
    members: &mut Vec<(String, Counts)>,
) -> pi::EnumItem {
    let cases = c
        .cases
        .iter()
        .map(|(name, v)| {
            let lit = match v {
                Some(Expr::Int(i)) => Some(pi::ScalarLit::Int(*i)),
                Some(Expr::Str(t)) => Some(pi::ScalarLit::Str(t.clone())),
                _ => None,
            };
            (name.clone(), lit)
        })
        .collect();
    let backing = c.backing.as_deref().map(|b| {
        if b == "int" {
            pi::Backing::Int
        } else {
            pi::Backing::Str
        }
    });
    let mut methods = Vec::new();
    for m in c.methods.values() {
        let (mut method, g, n) = method_code(world, c, m);
        add_member(counts, members, &m.php, n, g.is_empty());
        let (_, mut entry) = signature(world, m);
        entry.translated = g.is_empty();
        gaps.extend(g);
        catalog.methods.insert(m.php.to_ascii_lowercase(), entry);
        if m.public {
            method.api = Some(api_args(world, c, m));
        }
        methods.push(method);
    }
    pi::EnumItem {
        cases,
        backing,
        methods,
    }
}

fn render_struct(
    world: &World,
    c: &ClassInfo,
    catalog: &mut CatalogClass,
    gaps: &mut Vec<Gap>,
    counts: &mut Counts,
    members: &mut Vec<(String, Counts)>,
) -> pi::StructItem {
    let mut fields = Vec::new();
    for p in &c.props {
        fields.push(pi::Field {
            member: pi::Member {
                php: p.php.clone(),
                name: p.rust.clone(),
            },
            ty: world.ir_ty(&p.ty),
            public: p.public,
        });
        if p.public {
            catalog.properties.insert(
                p.php.clone(),
                (
                    pi::Member {
                        php: p.php.clone(),
                        name: p.rust.clone(),
                    },
                    world.ir_ty(&p.ty),
                ),
            );
        }
    }
    // Constants.
    let mut consts = Vec::new();
    for (name, value, public) in &c.consts {
        match const_scalar(value) {
            Some((lit, neg)) => {
                if *public {
                    let (kind, ty) = match &lit {
                        pi::ScalarLit::Str(_) => (pi::ConstKind::Str, T::Str),
                        pi::ScalarLit::Int(_) => (pi::ConstKind::Scalar, T::Int),
                        pi::ScalarLit::Float(_) => (pi::ConstKind::Scalar, T::Float),
                        pi::ScalarLit::Bool(_) => (pi::ConstKind::Scalar, T::Bool),
                    };
                    let read = pi::ExprKind::ClassConst {
                        class: world.cref(&c.fqn),
                        name: name.clone(),
                        kind,
                    };
                    catalog.constants.insert(name.clone(), nk(world, read, &ty));
                }
                consts.push(pi::ConstItem {
                    name: name.clone(),
                    public: *public,
                    value: pi::ConstValue::Scalar { lit, neg },
                });
            }
            None => {
                let mut t = Tr::new(world, c, None, CtxKind::Static);
                match t.expr_as(value, &T::Value) {
                    Some(code) if t.gaps.is_empty() => {
                        consts.push(pi::ConstItem {
                            name: name.clone(),
                            public: *public,
                            value: pi::ConstValue::Array(Box::new(code)),
                        });
                        if *public {
                            let read = pi::ExprKind::ClassConst {
                                class: world.cref(&c.fqn),
                                name: name.clone(),
                                kind: pi::ConstKind::Array,
                            };
                            catalog
                                .constants
                                .insert(name.clone(), nk(world, read, &T::Value));
                        }
                    }
                    _ => gaps.extend(t.gaps),
                }
            }
        }
    }
    // Constructor.
    let ctor = c.method("__construct");
    let (ctor_item, ctor_gaps, ctor_counts) = constructor(world, c, ctor);
    add_member(
        counts,
        members,
        "__construct",
        ctor_counts,
        ctor_gaps.is_empty(),
    );
    gaps.extend(ctor_gaps.iter().cloned());
    let ctor_info = ctor_info(c, ctor);
    let (_, ctor_entry) = signature(world, &ctor_info);
    let mut ctor_entry = ctor_entry;
    ctor_entry.translated = ctor_gaps.is_empty();
    ctor_entry.ret_shown = c.rust.clone();
    catalog.constructor = Some(ctor_entry);
    let api_construct = api_args(world, c, &ctor_info);
    let mut methods = Vec::new();
    for m in c.methods.values() {
        if m.php.eq_ignore_ascii_case("__construct") {
            continue;
        }
        let (mut method, g, n) = method_code(world, c, m);
        add_member(counts, members, &m.php, n, g.is_empty());
        gaps.extend(g.iter().cloned());
        let (_, mut entry) = signature(world, m);
        entry.translated = g.is_empty();
        catalog.methods.insert(m.php.to_ascii_lowercase(), entry);
        if m.public {
            method.api = Some(api_args(world, c, m));
        }
        methods.push(method);
    }
    // Interfaces.
    let mut impls = Vec::new();
    for iface in &c.implements {
        let Some(i) = world.class(iface) else {
            continue;
        };
        if i.kind != CKind::Interface {
            continue;
        }
        let mut methods = Vec::new();
        for im in i.methods.values() {
            if im.is_static {
                continue;
            }
            let Some(m) = c.method(&im.php) else { continue };
            let (sig, _) = signature(world, im);
            methods.push(pi::ImplMethod {
                iface_method: member_of(im),
                sig,
                method: member_of(m),
                args: im.params.iter().map(|p| p.php.clone()).collect(),
            });
        }
        impls.push(pi::TraitImpl {
            iface: world.cref(&i.fqn),
            methods,
        });
    }
    pi::StructItem {
        fields,
        consts,
        ctor: ctor_item,
        methods,
        impls,
        api_construct,
    }
}

/// The constructor as a method, for signatures (no constructor: no parameters).
fn ctor_info(c: &ClassInfo, ctor: Option<&MethodInfo>) -> MethodInfo {
    match ctor {
        Some(m) => {
            let mut m = m.clone();
            m.is_static = true;
            m.rust = "new".to_owned();
            m.ret = T::Obj(c.fqn.clone());
            m
        }
        None => MethodInfo {
            php: "__construct".to_owned(),
            rust: "new".to_owned(),
            is_static: true,
            public: true,
            params: Vec::new(),
            ret: T::Obj(c.fqn.clone()),
            mut_self: false,
            func: FunctionLike {
                name: "__construct".to_owned(),
                line: c.line,
                end_line: c.line,
                params: Vec::new(),
                returns: None,
                body: Vec::new(),
                is_static: false,
                visibility: Visibility::Public,
                uses: Vec::new(),
                arrow: false,
                doc: None,
                is_abstract: false,
                attributes: Vec::new(),
            },
            sig_gap: None,
            declared: None,
        },
    }
}

fn constructor(
    world: &World,
    c: &ClassInfo,
    ctor: Option<&MethodInfo>,
) -> (pi::Constructor, Vec<Gap>, (usize, usize)) {
    let info = ctor_info(c, ctor);
    let (mut sig, _) = signature(world, &info);
    let mut t = Tr::new(world, c, Some(&info), CtxKind::Constructor);
    let mut gaps = Vec::new();
    if let Some(g) = &info.sig_gap {
        gaps.push(g.clone());
    }
    // Field initializers: promoted parameters, then defaults.
    let mut fields = Vec::new();
    let mut pending = BTreeSet::new();
    for p in &c.props {
        let member = pi::Member {
            php: p.php.clone(),
            name: p.rust.clone(),
        };
        if p.promoted {
            let init = match info.params.iter().find(|q| q.php == p.php) {
                Some(q) => pi::FieldInit::Param {
                    var: q.php.clone(),
                    ty: world.ir_ty(&q.ty),
                },
                None => pi::FieldInit::Default,
            };
            fields.push((member, init));
        } else {
            let init = match &p.default {
                Some(d) => t.expr_as(d, &p.ty).map(pi::FieldInit::Expr),
                None => match &p.ty {
                    T::Value => Some(pi::FieldInit::Null),
                    T::Opt(_) => Some(pi::FieldInit::NoneOpt),
                    T::Obj(_) => {
                        pending.insert(p.php.clone());
                        None
                    }
                    _ => {
                        let assigned = info.func.body.iter().any(|s| {
                            let mut found = false;
                            php::visit_stmt(s, &mut |e| {
                                if let Expr::Assign { target, .. } = e
                                    && this_prop(target) == Some(p.php.as_str())
                                {
                                    found = true;
                                }
                            });
                            found
                        });
                        if assigned {
                            Some(pi::FieldInit::Zero(world.ir_ty(&p.ty)))
                        } else {
                            t.gap(
                                c.line,
                                GapClass::NotYet,
                                "typed property without a default",
                                format!("`${}`", p.php),
                            );
                            None
                        }
                    }
                },
            };
            if let Some(init) = init {
                fields.push((member, init));
            }
        }
    }
    // An object has no null or zero initializer. Lift leading assignments in
    // PHP order while no expression needs the instance being constructed.
    let mut stmts = info.func.body.as_slice();
    while !pending.is_empty() {
        let [
            Stmt::Expr(
                line,
                Expr::Assign {
                    op: AssignOp::Assign,
                    target,
                    value,
                },
            ),
            rest @ ..,
        ] = stmts
        else {
            break;
        };
        let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = &**target
        else {
            break;
        };
        let Some(p) = c.prop(name) else {
            break;
        };
        let mut reads_this = false;
        php::visit_expr(value, &mut |e| reads_this |= php::is_this(e));
        if !php::is_this(object) || reads_this || !pending.contains(name) {
            break;
        }
        t.line = *line;
        let Some(init) = t.expr_as(value, &p.ty) else {
            break;
        };
        fields.push((
            pi::Member {
                php: p.php.clone(),
                name: p.rust.clone(),
            },
            pi::FieldInit::Expr(init),
        ));
        pending.remove(name);
        stmts = rest;
    }
    if let Some(name) = pending.first() {
        t.gap(
            info.func.line,
            GapClass::NotYet,
            "object property without a leading independent initializer",
            format!("`$this->{name}`"),
        );
    }
    let body = t.body(stmts);
    for p in &mut sig.params {
        p.reassigned = t.mutated.contains(&p.var);
    }
    gaps.extend(t.gaps.iter().cloned());
    let counts = (t.counts.0, if gaps.is_empty() { t.counts.0 } else { 0 });
    let decl_line = ctor.map(|m| m.func.line);
    let hoisted = t.hoisted;
    let mut body = body;
    let mut counts = counts;
    if !world.objects.changed.is_empty()
        && let Some(block) = &mut body
        && let Some(copy) = copies::constructor(world, &sig, &mut fields, block)
    {
        counts.1 = 0;
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: copies::GAP.to_owned(),
            location: Some(format!("{}:{}", info.file(c), info.func.line)),
            evidence: copy,
            bridge: None,
        });
    }
    let body = match body {
        Some(block) if gaps.is_empty() => pi::CtorBody::Translated {
            fields,
            this_mut: t.this_mut,
            block,
        },
        _ => {
            let printed = gaps.clone();
            if gaps.is_empty() {
                gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "constructor".to_owned(),
                    location: Some(format!("{}:{}", c.file, c.line)),
                    evidence: String::new(),
                    bridge: None,
                });
            }
            pi::CtorBody::NotTranslated { gaps: printed }
        }
    };
    (
        pi::Constructor {
            decl_line,
            sig,
            hoisted,
            body,
        },
        gaps,
        counts,
    )
}

/// Parameters the body assigns to outside its closures (`$value = trim($value)`,
/// `$list[] = $x`, `$n++`): their binding is `mut`.
fn reassigned_params(m: &MethodInfo) -> BTreeSet<String> {
    fn base(e: &Expr) -> Option<&str> {
        match e {
            Expr::Var(n) => Some(n),
            Expr::Index(inner, _) => base(inner),
            _ => None,
        }
    }
    fn walk(e: &Expr, out: &mut BTreeSet<String>) {
        match e {
            Expr::Closure(_) => return,
            Expr::Assign { target, .. } => {
                if let Some(n) = base(target) {
                    out.insert(n.to_owned());
                }
            }
            Expr::Unary(
                php::UnOp::PreInc | php::UnOp::PreDec | php::UnOp::PostInc | php::UnOp::PostDec,
                x,
            ) => {
                if let Some(n) = base(x) {
                    out.insert(n.to_owned());
                }
            }
            _ => {}
        }
        php::for_each_child(e, &mut |c| walk(c, out));
    }
    let mut out = BTreeSet::new();
    for st in &m.func.body {
        php::for_each_expr_in_stmt(st, &mut |e| walk(e, &mut out));
    }
    m.params
        .iter()
        .filter(|p| out.contains(&p.php))
        .map(|p| p.rust.clone())
        .collect()
}

fn method_code(
    world: &World,
    c: &ClassInfo,
    m: &MethodInfo,
) -> (pi::Method, Vec<Gap>, (usize, usize)) {
    let (mut sig, _) = signature(world, m);
    // Enum cases are values too. Borrowed object parameters that the body
    // rebinds stop in check_reassignment before a signature is emitted.
    let reassigned = reassigned_params(m);
    for (p, info) in sig.params.iter_mut().zip(&m.params) {
        p.reassigned = reassigned.contains(&info.rust);
    }
    let method = |sig: pi::Signature, body: pi::MethodBody| pi::Method {
        member: member_of(m),
        public: m.public,
        file: m.file(c).to_owned(),
        line: m.func.line,
        doc: m.func.doc.clone(),
        sig,
        body,
        api: None,
    };
    if m.func.is_abstract {
        // PHP never calls it here: the class is abstract (it can't be instantiated), and each
        // concrete subclass has the method of its own.
        return (method(sig, pi::MethodBody::Abstract), Vec::new(), (0, 0));
    }
    let mut gaps = Vec::new();
    if let Some(g) = &m.sig_gap {
        gaps.push(g.clone());
    }
    let mut t = Tr::new(
        world,
        c,
        Some(m),
        if m.is_static {
            CtxKind::Static
        } else {
            CtxKind::Method
        },
    );
    let body = if gaps.is_empty() {
        t.body(&m.func.body)
    } else {
        None
    };
    gaps.extend(t.gaps.iter().cloned());
    let total = {
        let mut n = 0;
        for st in &m.func.body {
            php::visit_stmt(st, &mut |_| n += 1);
        }
        n
    };
    match body {
        Some(block) if gaps.is_empty() => {
            let mut unused = Vec::new();
            for p in &m.params {
                let mut used = false;
                for st in &m.func.body {
                    php::visit_stmt(st, &mut |e| {
                        if matches!(e, Expr::Var(n) if *n == p.php) {
                            used = true;
                        }
                    });
                    closure_uses(st, &p.php, &mut used);
                }
                if !used {
                    unused.push(p.php.clone());
                }
            }
            let body = pi::MethodBody::Translated {
                hoisted: t.hoisted,
                unused,
                block,
            };
            (method(sig, body), gaps, (total, total))
        }
        _ => {
            if gaps.is_empty() {
                gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "method body".to_owned(),
                    location: Some(format!("{}:{}", c.file, m.func.line)),
                    evidence: String::new(),
                    bridge: None,
                });
            }
            let body = pi::MethodBody::NotTranslated { gaps: gaps.clone() };
            (method(sig, body), gaps, (total, 0))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The API the equivalence driver calls
// ---------------------------------------------------------------------------------------------

/// How the equivalence driver passes a method's arguments, or `None` when it can't (a default
/// that isn't translated, a nullable object).
fn api_args(world: &World, c: &ClassInfo, m: &MethodInfo) -> Option<Vec<pi::ApiParam>> {
    let mut out = Vec::new();
    for (i, p) in m.params.iter().enumerate() {
        let default = match p.default.as_ref() {
            Some(d) => {
                let mut t = Tr::new(world, c, Some(m), CtxKind::Static);
                let dv = t.expr_as(d, &T::Value)?;
                if !t.gaps.is_empty() {
                    return None;
                }
                Some(dv)
            }
            None => None,
        };
        match &p.ty {
            T::Obj(cls) => {
                if !world.accepts_object_value(cls) {
                    return None;
                }
                world.class(cls)?;
            }
            T::Opt(inner) if matches!(**inner, T::Obj(_)) => return None,
            _ => {}
        }
        out.push(pi::ApiParam {
            index: i,
            ty: world.ir_ty(&p.ty),
            default,
        });
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Islands: a body's expressions over PHP values, translated by these rules
// ---------------------------------------------------------------------------------------------

/// What a body translator hands these rules: PHP code over variables of known types, and the
/// nodes it translated itself (its operands: a model's field, a request's value), each bound
/// to a variable of the island.
pub(crate) struct Island<'a> {
    /// Variables the code reads or writes, with their types. Objects are references.
    pub vars: Vec<(String, T)>,
    /// Nodes already translated, by address: (the variable that holds the value, its type).
    pub overrides: Vec<(usize, String, T)>,
    /// The PHP file and line, for gaps; whether the file declares `strict_types`.
    pub file: &'a str,
    pub line: u32,
    pub strict: bool,
    /// The variables are parameters (objects by reference); otherwise owned locals.
    pub params: bool,
}

impl World {
    /// The Rust path of a class's struct, for a body's types.
    /// Whether `fqn` is one of the app's interfaces the services translator turned into a trait.
    pub(crate) fn interface(&self, fqn: &str) -> bool {
        self.is_interface(fqn) && !self.changes(fqn)
    }

    /// The class a body's object of `fqn` is: a class's object, an interface's object, an enum's
    /// case (a `Copy` value: v0.12, an island gives a body `Kind::from(..)`).
    pub(crate) fn body_ref(&self, fqn: &str) -> Option<pi::ClassRef> {
        self.class(fqn).map(|_| self.cref(fqn))
    }

    /// The app interfaces class `fqn` implements (its own and inherited ones).
    pub(crate) fn interfaces_of(&self, fqn: &str) -> Vec<String> {
        self.class(fqn).map_or_else(Vec::new, |c| {
            c.implements
                .iter()
                .filter(|i| self.is_interface(i))
                .cloned()
                .collect()
        })
    }

    /// How Laravel's container builds class `fqn` with `app(..)` (generators v0.10), as far as
    /// the generator follows it: `Ok(Ok(class))` builds a new object of the class with its
    /// constructor (no arguments, no binding that builds something else), `Ok(Err(..))` when the
    /// container fails, with PHP's exception (class, message), and `Err` when it can't tell.
    pub(crate) fn container_build(
        &self,
        fqn: &str,
    ) -> std::result::Result<std::result::Result<pi::ClassRef, (String, String)>, String> {
        self.container_build_at(fqn, 0)
    }

    fn container_build_at(
        &self,
        fqn: &str,
        depth: usize,
    ) -> std::result::Result<std::result::Result<pi::ClassRef, (String, String)>, String> {
        let Some(c) = self.class(fqn) else {
            return Err(format!("`{fqn}` isn't one of the app's service classes"));
        };
        if c.kind != CKind::Class || c.is_abstract {
            return Ok(Err((
                "Illuminate\\Contracts\\Container\\BindingResolutionException".to_owned(),
                format!("Target [{fqn}] is not instantiable."),
            )));
        }
        if let Some(b) = self.bindings.get(fqn).and_then(|bs| {
            bs.iter()
                .find(|b| b.closure || b.concrete.as_deref().is_some_and(|x| x != fqn))
        }) {
            return Err(format!(
                "`{fqn}` is bound in a service provider ({})",
                b.source
            ));
        }
        let Some(ctor) = c.method("__construct") else {
            return Ok(Ok(self.cref(fqn)));
        };
        // Laravel 13 `Container::resolveDependencies`: a class parameter is built in turn; a
        // primitive one takes its default, `null` when it's nullable, and fails otherwise
        // (`unresolvablePrimitive`).
        let mut needs_args = false;
        for (i, p) in ctor.func.params.iter().enumerate() {
            if p.default.is_some() || p.variadic {
                continue;
            }
            let hint = p.hint.clone().unwrap_or_default();
            let class_hint = self.classes.contains_key(hint.trim_start_matches('\\'));
            if class_hint {
                if depth >= 3 {
                    return Err(format!("`{fqn}`'s dependencies nest too deep"));
                }
                match self.container_build_at(hint.trim_start_matches('\\'), depth + 1)? {
                    Ok(_) => {
                        needs_args = true;
                        continue;
                    }
                    Err(e) => return Ok(Err(e)),
                }
            }
            if p.nullable {
                needs_args = true;
                continue;
            }
            let shown = if hint.is_empty() {
                format!("${}", p.name)
            } else {
                format!("{hint} ${}", p.name)
            };
            return Ok(Err((
                "Illuminate\\Contracts\\Container\\BindingResolutionException".to_owned(),
                format!(
                    "Unresolvable dependency resolving [Parameter #{i} [ <required> {shown} ]] in class {fqn}"
                ),
            )));
        }
        if needs_args {
            return Err(format!(
                "`{fqn}::__construct` takes arguments the container would resolve ({}:{})",
                c.file, ctor.func.line
            ));
        }
        Ok(Ok(self.cref(fqn)))
    }

    /// The class `fqn`, when it is a class (not an interface or an enum).
    pub(crate) fn class_ref_of(&self, fqn: &str) -> Option<pi::ClassRef> {
        self.class(fqn)
            .filter(|c| c.kind == CKind::Class)
            .map(|_| self.cref(fqn))
    }

    /// Whether `fqn` is a container singleton the app's service providers fill
    /// (`cognate_booted()`): a body may read it (a fresh copy of the booted state each time).
    pub(crate) fn booted(&self, fqn: &str) -> bool {
        self.booted.contains(fqn) && !self.changes(fqn)
    }

    /// Whether calling `method` of `fqn` (`__construct` for `new`) never reaches a method that
    /// isn't translated.
    pub(crate) fn fully_translated(&self, fqn: &str, method: &str) -> bool {
        self.fully.contains(&key(fqn, method))
    }

    /// Whether the member (`php_ir::member_key`) and all it runs are translated methods known by
    /// their class. Such code only computes: the services' tree has nothing that queries, sends
    /// a job, an event or mail, or starts a tenant, so a method that does isn't translated.
    pub(crate) fn only_computes(&self, member: &str) -> bool {
        self.known.contains(member)
    }

    /// Whether `method` of `fqn` changes the object (`&mut self`).
    pub(crate) fn method_mutates(&self, fqn: &str, method: &str) -> bool {
        self.class(fqn)
            .and_then(|c| c.method(method))
            .is_some_and(|m| m.mut_self)
    }

    /// Whether the services translator knows `fqn` (a class, an interface or an enum).
    pub(crate) fn has_class(&self, fqn: &str) -> bool {
        self.class(fqn).is_some()
    }

    /// The one class or interface of the app whose short name is `short` (a docblock's type,
    /// written as the file imports it), or `None` when there is none or more than one
    /// (generators v0.11).
    pub(crate) fn class_by_basename(&self, short: &str) -> Option<String> {
        let mut found = self
            .classes
            .keys()
            .filter(|fqn| fqn.rsplit('\\').next() == Some(short));
        let one = found.next()?.clone();
        found.next().is_none().then_some(one)
    }

    /// The interface `fqn`, when it is one: an untyped value turns into an object implementing
    /// it with the services' own conversion.
    pub(crate) fn iface_ref(&self, fqn: &str) -> Option<pi::ClassRef> {
        self.class(fqn)
            .filter(|c| c.kind == CKind::Interface && self.covers_interface(fqn))
            .map(|_| self.cref(fqn))
    }

    /// Whether `fqn` is a class whose objects are values (no method mutates one): a body may
    /// keep and copy them.
    pub(crate) fn value_class(&self, fqn: &str) -> bool {
        !self.changes(fqn)
            && self
                .class(fqn)
                .is_some_and(|c| c.kind == CKind::Class && !c.methods.values().any(|m| m.mut_self))
    }
}

/// The module name of an island's class: no class lives there.
const ISLAND_MODULE: &str = "\u{0}island";

fn island_tr<'w>(world: &'w World, here: &'w ClassInfo, isl: &Island<'_>) -> Tr<'w> {
    let mut t = Tr::new(world, here, None, CtxKind::Static);
    for (n, ty) in &isl.vars {
        t.vars.insert(n.clone(), ty.clone());
        if isl.params {
            t.params.insert(n.clone());
        }
        t.declared.insert(n.clone());
    }
    for (addr, var, ty) in &isl.overrides {
        t.overrides
            .insert(*addr, xk(world, K::Var(var.clone()), ty.clone()));
    }
    t.line = isl.line;
    t
}

fn island_class(isl: &Island<'_>) -> ClassInfo {
    ClassInfo {
        fqn: String::new(),
        file: isl.file.to_owned(),
        line: isl.line,
        kind: CKind::Class,
        rust: String::new(),
        // No class lives in this module: every path is written in full.
        module: ISLAND_MODULE.to_owned(),
        strict: isl.strict,
        props: Vec::new(),
        consts: Vec::new(),
        methods: BTreeMap::new(),
        implements: Vec::new(),
        extends: None,
        cases: Vec::new(),
        backing: None,
        gaps: Vec::new(),
        doc: None,
        is_abstract: false,
    }
}

/// A PHP expression of a body, translated by the services rules: (the tree of a value of its
/// own, which may throw; its type), or the gaps.
pub(crate) fn island_expr(
    world: &World,
    isl: &Island<'_>,
    e: &Expr,
) -> Result<(pi::Expr, T), Vec<Gap>> {
    let here = island_class(isl);
    let mut t = island_tr(world, &here, isl);
    let x = t.expr(e);
    match x {
        Some(x) if t.gaps.is_empty() => {
            let mut node = if x.place && !matches!(x.ty, T::Int | T::Float | T::Bool) {
                nk(world, K::Cloned(Box::new(x.node)), &x.ty)
            } else {
                x.node
            };
            if let Some(copy) = copies::island_expr(world, &mut node) {
                t.gap(isl.line, GapClass::NotYet, copies::GAP, copy);
                return Err(t.gaps);
            }
            reaches_only_translated(world, isl, node.callees())?;
            Ok((node, x.ty))
        }
        _ => Err(t.gaps),
    }
}

/// An island that runs a member that isn't translated in full is refused: it would answer
/// `Cognate\NotTranslated` there.
fn reaches_only_translated(
    world: &World,
    isl: &Island<'_>,
    callees: Vec<String>,
) -> Result<(), Vec<Gap>> {
    let missing: Vec<String> = callees
        .into_iter()
        .filter(|k| !world.fully.contains(k))
        .map(|k| format!("`{k}`"))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(vec![Gap {
        class: GapClass::NotYet,
        construct: "a call that reaches a method that isn't translated in full".to_owned(),
        location: Some(format!("{}:{}", isl.file, isl.line)),
        evidence: missing.join(", "),
        bridge: None,
    }])
}

/// PHP statements of a body (no `return`), translated by the services rules: their tree, or
/// the gaps. The variables they assign must be bound `mut`.
pub(crate) fn island_stmts(
    world: &World,
    isl: &Island<'_>,
    stmts: &[Stmt],
) -> Result<pi::Block, Vec<Gap>> {
    let here = island_class(isl);
    let mut t = island_tr(world, &here, isl);
    let code = t.body(stmts);
    match code {
        // A variable first assigned inside one of its blocks (a loop's key and value) is declared
        // at the island's top, inside its block: the body never sees it.
        Some(mut code) if t.gaps.is_empty() => {
            if let Some(copy) = copies::island_body(world, &mut code) {
                t.gap(isl.line, GapClass::NotYet, copies::GAP, copy);
                return Err(t.gaps);
            }
            reaches_only_translated(world, isl, code.callees())?;
            Ok(code)
        }
        _ => Err(t.gaps),
    }
}

// ---------------------------------------------------------------------------------------------
// The body translator
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum CtxKind {
    Method,
    Static,
    Constructor,
}

/// A translated expression: its node of the tree (`php_ir`), its type, and whether it names a
/// variable or a field (reading it as a value of its own copies it).
#[derive(Debug, Clone)]
struct X {
    node: pi::Expr,
    ty: T,
    place: bool,
}

/// A node of the tree, with the tree's type of `ty`.
fn nk(world: &World, kind: pi::ExprKind, ty: &T) -> pi::Expr {
    pi::Expr {
        kind,
        ty: world.ir_ty(ty),
    }
}

/// A translated expression of a new node.
fn xk(world: &World, kind: pi::ExprKind, ty: T) -> X {
    xn(nk(world, kind, &ty), ty)
}

/// A translated expression of a node.
fn xn(node: pi::Expr, ty: T) -> X {
    X {
        place: node.is_place(),
        node,
        ty,
    }
}

/// `x`'s node, for a node over it.
fn bx(x: &X) -> Box<pi::Expr> {
    Box::new(x.node.clone())
}

/// Rust's call_code computes an owned static call before reborrowing the
/// object parameters. Go passes the same pointers after the call finishes.
/// Accept one such expression among bare references. Moving a field read
/// or a second expression could change what PHP observes.
fn prepared_value_call(args: &[pi::Expr]) -> Option<usize> {
    let mut prepared = None;
    let mut has_mut = false;
    for (i, arg) in args.iter().enumerate() {
        match &arg.kind {
            K::Ref {
                x,
                mutable,
                reborrow: true,
            } if matches!(x.kind, K::Var(_)) => has_mut |= *mutable,
            K::Owned(value)
                if prepared.is_none()
                    && matches!(value.ty, pi::Ty::Value)
                    && matches!(value.kind, K::StaticCall { .. }) =>
            {
                prepared = Some(i);
            }
            _ => return None,
        }
    }
    if has_mut { prepared } else { None }
}

/// A call holds its receiver and its earlier object arguments while it
/// evaluates the remaining arguments. Even an integer result can hide a
/// second, mutable borrow (for example `$c->read($c->bump())`).
fn nested_borrow_conflict(world: &World, call: &mut pi::Expr) -> Option<String> {
    fn path(e: &pi::Expr) -> Option<Vec<&str>> {
        match &e.kind {
            K::This => Some(vec!["this"]),
            K::Var(name) => Some(vec![name.as_str()]),
            K::Prop { object, field } => {
                let mut parts = path(object)?;
                parts.push(&field.php);
                Some(parts)
            }
            _ => None,
        }
    }

    fn conflict(world: &World, e: &mut pi::Expr, held: &[Vec<&str>]) -> Option<String> {
        let target = match &e.kind {
            K::MethodCall { object, method, .. } => match &object.ty {
                pi::Ty::Obj(c) if world.method_mutates(&c.fqn, &method.php) => {
                    Some(object.as_ref())
                }
                _ => None,
            },
            K::Ref {
                x, mutable: true, ..
            } => Some(x.as_ref()),
            _ => None,
        };
        // One borrow includes the other. Sibling fields are independent.
        if let Some(write) = target.and_then(path)
            && held
                .iter()
                .any(|p| p.starts_with(&write) || write.starts_with(p))
        {
            return Some(format!("`${}`", write.join("->")));
        }
        let mut found = None;
        e.for_each_child_mut(&mut |_| {}, &mut |child| {
            if found.is_none() {
                found = conflict(world, child, held);
            }
        });
        found
    }

    let mut held = Vec::new();
    let args = match &mut call.kind {
        K::MethodCall { object, args, .. } | K::NullsafeCall { object, args, .. } => {
            held.extend(path(object));
            args
        }
        K::New { args, .. } | K::StaticCall { args, .. } => args,
        _ => return None,
    };
    let receiver_count = held.len();
    let prepared = prepared_value_call(args);
    for (i, arg) in args.iter_mut().enumerate() {
        // The receiver is already in use even during a prepared argument.
        let borrowed = if prepared == Some(i) {
            &held[..receiver_count]
        } else {
            &held[..]
        };
        if !borrowed.is_empty()
            && let Some(place) = conflict(world, arg, borrowed)
        {
            return Some(place);
        }
        if let K::Ref { x, .. } | K::OptRef(x) = &arg.kind {
            held.extend(path(x));
        }
    }
    None
}

/// A method as the tree names it.
fn member_of(m: &MethodInfo) -> pi::Member {
    pi::Member {
        php: m.php.clone(),
        name: m.rust.clone(),
    }
}

struct Tr<'w> {
    world: &'w World,
    class: &'w ClassInfo,
    method: Option<&'w MethodInfo>,
    kind: CtxKind,
    vars: BTreeMap<String, T>,
    /// Variables declared so far (their `let` written).
    declared: BTreeSet<String>,
    /// Variables assigned more than once or borrowed `&mut`.
    mutated: BTreeSet<String>,
    /// Parameters (bound by the signature).
    params: BTreeSet<String>,
    gaps: Vec<Gap>,
    counts: (usize, usize),
    this_mut: bool,
    hoisted: bool,
    line: u32,
    closure_depth: usize,
    /// A typing pass: the code is thrown away, only the variable types are kept.
    typing: bool,
    /// Nodes another translator already translated (an island's operands), by address.
    overrides: HashMap<usize, X>,
    /// Nullable variables PHP's flow has proved non-null here (generators v0.10): after
    /// `if ($x === null) { throw ...; }`, inside `if ($x !== null) { .. }`, after `$x = <not
    /// null>`. A read of one is its value (`.expect`: the check is above it).
    narrowed: BTreeSet<String>,
}

impl<'w> Tr<'w> {
    fn new(
        world: &'w World,
        class: &'w ClassInfo,
        method: Option<&'w MethodInfo>,
        kind: CtxKind,
    ) -> Self {
        let mut vars = BTreeMap::new();
        let mut params = BTreeSet::new();
        if let Some(m) = method {
            for p in &m.params {
                vars.insert(p.php.clone(), p.ty.clone());
                params.insert(p.php.clone());
            }
        }
        Self {
            world,
            class,
            method,
            kind,
            vars,
            declared: BTreeSet::new(),
            mutated: BTreeSet::new(),
            params,
            gaps: Vec::new(),
            counts: (0, 0),
            this_mut: false,
            hoisted: false,
            line: method.map_or(class.line, |m| m.func.line),
            closure_depth: 0,
            typing: false,
            overrides: HashMap::new(),
            narrowed: BTreeSet::new(),
        }
    }

    /// Whether the body's file writes a text that is a number another way than PHP writes an
    /// integer; true for a file outside the app's sources.
    fn writes_numbers(&self) -> bool {
        let file = self
            .method
            .map_or(self.class.file.as_str(), |m| m.file(self.class));
        self.world.writes_numbers.get(file).copied().unwrap_or(true)
    }

    fn gap(&mut self, line: u32, class: GapClass, construct: &str, evidence: String) {
        self.gaps.push(Gap {
            class,
            construct: construct.to_owned(),
            location: Some(format!(
                "{}:{line}",
                self.method
                    .map_or(self.class.file.as_str(), |m| m.file(self.class))
            )),
            evidence,
            bridge: None,
        });
    }

    fn not_yet<R>(&mut self, construct: &str, evidence: impl Into<String>) -> Option<R> {
        let line = self.line;
        self.gap(line, GapClass::NotYet, construct, evidence.into());
        None
    }

    /// A node of the tree, with the tree's type of `ty`.
    fn nd(&self, kind: pi::ExprKind, ty: &T) -> pi::Expr {
        nk(self.world, kind, ty)
    }

    /// A translated expression of a new node.
    fn mk(&self, kind: pi::ExprKind, ty: T) -> X {
        xk(self.world, kind, ty)
    }

    /// Translates a body: types the variables first (until they settle), then builds it.
    fn body(&mut self, stmts: &[Stmt]) -> Option<pi::Block> {
        let mut total = 0;
        for st in stmts {
            php::visit_stmt(st, &mut |_| total += 1);
        }
        self.counts.0 = total;
        // Typing passes: translate without keeping the code, joining assignment types.
        for _ in 0..4 {
            let before = self.vars.clone();
            let saved_gaps = self.gaps.len();
            let mut probe = Tr {
                world: self.world,
                class: self.class,
                method: self.method,
                kind: self.kind,
                vars: self.vars.clone(),
                declared: self.params.clone(),
                mutated: BTreeSet::new(),
                params: self.params.clone(),
                gaps: Vec::new(),
                counts: (0, 0),
                this_mut: false,
                hoisted: false,
                line: self.line,
                closure_depth: 0,
                typing: true,
                overrides: self.overrides.clone(),
                narrowed: self.narrowed.clone(),
            };
            let _ = probe.stmts(stmts);
            self.vars = probe.vars;
            self.gaps.truncate(saved_gaps);
            if self.vars == before {
                break;
            }
        }
        // Variables first assigned inside a nested block, or read before their first
        // assignment, are declared at the top.
        let mut hoisted = Vec::new();
        let order = first_assignments(stmts);
        let mut used_before = BTreeSet::new();
        uses_before_assign(stmts, &mut BTreeSet::new(), &mut used_before);
        for (name, ty) in self.vars.clone() {
            if self.params.contains(&name) || name == "this" {
                continue;
            }
            let top_level = order.get(&name).copied().unwrap_or(false);
            if !top_level && block_local(stmts, &name) {
                // Declared where it is first assigned, inside the one block that uses it.
                continue;
            }
            if !top_level || used_before.contains(&name) {
                if matches!(ty, T::Obj(_)) {
                    self.not_yet::<()>(
                        "object variable first assigned inside a block",
                        format!("`${name}`"),
                    );
                    continue;
                }
                hoisted.push((name.clone(), self.world.ir_ty(&ty)));
                self.declared.insert(name.clone());
                self.hoisted = true;
            }
        }
        for p in self.params.clone() {
            self.declared.insert(p);
        }
        let mut code = self.stmts(stmts)?;
        if !self.gaps.is_empty() {
            return None;
        }
        let comparisons = identity::Comparisons::default();
        for stmt in &mut code {
            comparisons.stmt(stmt);
        }
        if let Some(reason) = comparisons.take_gap() {
            return self.not_yet(reason, "");
        }
        let fall_off =
            (!always_returns(stmts) && self.kind != CtxKind::Constructor).then(|| self.fall_off());
        // `let mut` only where a variable changes.
        for s in &mut code {
            resolve_lets(s, &self.mutated);
        }
        Some(pi::Block {
            hoisted,
            stmts: code,
            fall_off,
        })
    }

    /// What falling off the end of the body does: nothing for `void` (and code outside a
    /// method), PHP's null without a return type, the `TypeError` of PHP's return type check
    /// otherwise, which names the class that declares the method and the type as PHP spells it.
    fn fall_off(&self) -> pi::FallOff {
        let Some(m) = self.method else {
            return pi::FallOff::Nothing;
        };
        let class = m
            .declared
            .as_ref()
            .map_or(self.class.fqn.as_str(), |(c, _)| c.as_str());
        match m.func.returns.as_deref() {
            None => pi::FallOff::Null(self.world.ir_ty(&m.ret)),
            Some(h) if h.eq_ignore_ascii_case("void") => pi::FallOff::Nothing,
            Some(h) if h.eq_ignore_ascii_case("never") => {
                pi::FallOff::Never(format!("{class}::{}", m.php))
            }
            Some(h) => pi::FallOff::TypeError(format!(
                "{class}::{}(): Return value must be of type {h}, none returned",
                m.php
            )),
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> Option<Vec<pi::Stmt>> {
        let mut out = Vec::new();
        let mut ok = true;
        for s in stmts {
            match self.stmt(s) {
                Some(mut code) => {
                    // Nested statements were checked in their own call.
                    // A constructor also has to account for field initializers.
                    if !self.typing
                        && self.kind != CtxKind::Constructor
                        && self.method.is_some()
                        && !self.world.objects.changed.is_empty()
                        && let Some(copy) = copies::statement(self.world, &self.params, &mut code)
                    {
                        self.gap(s.line(), GapClass::NotYet, copies::GAP, copy);
                        ok = false;
                    }
                    out.extend(code);
                }
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    fn stmt(&mut self, s: &Stmt) -> Option<Vec<pi::Stmt>> {
        self.line = s.line();
        match s {
            Stmt::Expr(_, e) => self.stmt_expr(e).map(|s| vec![s]),
            Stmt::Return(_, value) => {
                let ret = self.method.map_or(T::Void, |m| m.ret.clone());
                if self.closure_depth > 0 {
                    return self.not_yet("return inside a closure statement", "");
                }
                match value {
                    None => Some(vec![pi::Stmt::Return(None)]),
                    Some(Expr::Throw(inner)) => {
                        let t = self.throw(inner)?;
                        Some(vec![pi::Stmt::Throw(t)])
                    }
                    Some(v) => {
                        if self.kind == CtxKind::Constructor {
                            return self.not_yet("return in a constructor", "");
                        }
                        if let Expr::Call(f, args) = v
                            && matches!(f.as_str(), "app" | "resolve")
                            && args.len() == 1
                            && !matches!(args[0].value, Expr::ClassName(_))
                        {
                            let code = self.container_dispatch(&args[0].value, &ret)?;
                            return Some(vec![pi::Stmt::Return(Some(code))]);
                        }
                        let v = self.expr_as(v, &ret)?;
                        Some(vec![pi::Stmt::Return(Some(v))])
                    }
                }
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                // Null checks narrow: each branch starts with what the earlier conditions
                // being false and its own being true prove; after the statement, a variable
                // stays narrowed when every branch that falls through leaves it so.
                let entry = self.narrowed.clone();
                let mut falls: Vec<BTreeSet<String>> = Vec::new();
                let mut none_taken = entry.clone();
                let mut out = Vec::new();
                for (cond, body) in branches {
                    let c = self.cond(cond)?;
                    let (when_true, when_false) = null_checks(cond);
                    let mut here = none_taken.clone();
                    here.extend(when_true);
                    self.narrowed = here;
                    let b = self.stmts(body)?;
                    if !diverges(body) {
                        falls.push(self.narrowed.clone());
                    }
                    none_taken.extend(when_false);
                    out.push((c, b));
                }
                let otherwise = match otherwise {
                    Some(o) => {
                        self.narrowed = none_taken;
                        let b = self.stmts(o);
                        if !diverges(o) {
                            falls.push(self.narrowed.clone());
                        }
                        Some(b?)
                    }
                    None => {
                        falls.push(none_taken);
                        None
                    }
                };
                self.narrowed = match falls.split_first() {
                    Some((first, rest)) => first
                        .iter()
                        .filter(|v| rest.iter().all(|f| f.contains(*v)))
                        .cloned()
                        .collect(),
                    None => entry,
                };
                Some(vec![pi::Stmt::If {
                    branches: out,
                    otherwise,
                }])
            }
            Stmt::Foreach {
                subject,
                key,
                value,
                body,
                ..
            } => {
                for v in assigned_vars(body) {
                    self.narrowed.remove(&v);
                }
                let subj = self.expr(subject)?;
                let subject = self.to_value(&subj);
                let bind = |t: &mut Self, e: Option<&Expr>| -> Option<pi::LoopVar> {
                    match e {
                        None => Some(pi::LoopVar::Discard),
                        Some(Expr::Var(n)) => {
                            t.vars.insert(n.clone(), T::Value);
                            if t.declared.contains(n) {
                                t.mutated.insert(n.clone());
                                Some(pi::LoopVar::Existing(n.clone()))
                            } else {
                                Some(pi::LoopVar::Bind(n.clone()))
                            }
                        }
                        Some(other) => {
                            t.not_yet::<()>("foreach target", format!("{other:?}"));
                            None
                        }
                    }
                };
                let key = bind(self, key.as_ref())?;
                let value = bind(self, Some(value))?;
                let body = self.stmts(body)?;
                Some(vec![pi::Stmt::Foreach {
                    subject,
                    key,
                    value,
                    body,
                }])
            }
            Stmt::While { cond, body, .. } => {
                for v in assigned_vars(body) {
                    self.narrowed.remove(&v);
                }
                let cond = self.cond(cond)?;
                let body = self.stmts(body)?;
                Some(vec![pi::Stmt::While { cond, body }])
            }
            Stmt::Break(_) => Some(vec![pi::Stmt::Break]),
            Stmt::Continue(_) => Some(vec![pi::Stmt::Continue]),
            Stmt::Unset(_, targets) => {
                let mut out = Vec::new();
                for t in targets {
                    match t {
                        Expr::Index(base, Some(k)) => {
                            let place = self.write_place(base)?;
                            let k = self.expr(k)?;
                            out.push(pi::Stmt::Unset {
                                place,
                                key: self.to_value(&k),
                            });
                        }
                        other => {
                            self.not_yet("unset of a variable", format!("{other:?}"))?;
                        }
                    }
                }
                Some(out)
            }
            Stmt::Echo(..) => self.not_yet("echo in a service", ""),
            Stmt::Try { .. } => self.not_yet("try/catch", ""),
            Stmt::Unsupported(_, what) => {
                let class = if what == "goto" || what == "global" {
                    GapClass::Dynamic
                } else {
                    GapClass::NotYet
                };
                let line = self.line;
                self.gap(line, class, what, String::new());
                None
            }
        }
    }

    fn throw(&mut self, e: &Expr) -> Option<pi::Throw> {
        match e {
            Expr::New { class, args } => {
                if self.world.class(class).is_some() {
                    return self.not_yet("throwing an app exception class", class.clone());
                }
                if class.contains('\\') && !class.starts_with("Random\\") {
                    return self.not_yet("throwing a namespaced exception class", class.clone());
                }
                let message = match args.first() {
                    Some(a) if a.name.is_none() || a.name.as_deref() == Some("message") => {
                        Some(self.expr_as(&a.value, &T::Str)?)
                    }
                    _ => None,
                };
                Some(pi::Throw {
                    class: class.clone(),
                    message,
                })
            }
            other => self.not_yet("throw of an expression", format!("{other:?}")),
        }
    }

    fn stmt_expr(&mut self, e: &Expr) -> Option<pi::Stmt> {
        match e {
            Expr::Assign { op, target, value } => self.assign(*op, target, value),
            Expr::Unary(
                op @ (UnOp::PreInc | UnOp::PostInc | UnOp::PreDec | UnOp::PostDec),
                inner,
            ) => {
                let one = Expr::Int(1);
                let op = if matches!(op, UnOp::PreInc | UnOp::PostInc) {
                    AssignOp::Add
                } else {
                    AssignOp::Sub
                };
                self.assign(op, inner, &one)
            }
            Expr::Throw(inner) => {
                let t = self.throw(inner)?;
                Some(pi::Stmt::Throw(t))
            }
            other => {
                let x = self.expr(other)?;
                Some(pi::Stmt::Expr(x.node))
            }
        }
    }

    /// Where a write goes: a variable or `$this->prop` (marks it mutated).
    fn write_place(&mut self, e: &Expr) -> Option<pi::Place> {
        match e {
            Expr::Var(n) if n != "this" => {
                if !self.vars.contains_key(n) {
                    self.vars.insert(n.clone(), T::Value);
                }
                if !matches!(self.vars.get(n), Some(T::Value)) {
                    return self.not_yet("array write into a typed variable", format!("`${n}`"));
                }
                if !self.declared.contains(n) {
                    return self.not_yet(
                        "array write before the variable is assigned",
                        format!("`${n}`"),
                    );
                }
                self.mutated.insert(n.clone());
                Some(pi::Place::Var(n.clone()))
            }
            Expr::Prop { object, name, .. } if php::is_this(object) => {
                let p = self.class.prop(name)?;
                if !matches!(p.ty, T::Value) {
                    return self.not_yet(
                        "array write into a typed property",
                        format!("`$this->{name}`"),
                    );
                }
                self.this_mut = true;
                Some(pi::Place::Prop(pi::Member {
                    php: p.php.clone(),
                    name: p.rust.clone(),
                }))
            }
            other => self.not_yet("write target", format!("{other:?}")),
        }
    }

    /// The keys of `$a['k'][]` (outermost first) and the array they write into.
    fn index_path<'e>(&mut self, target: &'e Expr) -> Option<(Vec<Option<pi::Expr>>, &'e Expr)> {
        let mut path = Vec::new();
        let mut cur = target;
        while let Expr::Index(base, k) = cur {
            path.push(k.as_deref());
            cur = base;
        }
        path.reverse();
        let mut keys = Vec::new();
        for k in path {
            match k {
                None => keys.push(None),
                Some(k) => {
                    let kx = self.expr(k)?;
                    keys.push(Some(self.to_value_owned(&kx)));
                }
            }
        }
        Some((keys, cur))
    }

    /// PHP can replace a parameter's handle locally. A borrowed parameter
    /// cannot hold the replacement or change which object its caller owns.
    fn check_reassignment(&mut self, name: &str) -> Option<()> {
        if let Some(param) = self
            .method
            .and_then(|m| m.params.iter().find(|p| p.php == name))
        {
            let ty = match &param.ty {
                T::Opt(inner) => inner.as_ref(),
                ty => ty,
            };
            if let T::Obj(class) = ty
                && !self.world.is_enum(class)
            {
                return self.not_yet("reassignment of an object parameter", format!("`${name}`"));
            }
        }
        Some(())
    }

    fn assign(&mut self, op: AssignOp, target: &Expr, value: &Expr) -> Option<pi::Stmt> {
        // Compound assignments: `$x op= v` is `$x = $x op v`.
        if op != AssignOp::Assign {
            let bin = match op {
                AssignOp::Add => BinOp::Add,
                AssignOp::Sub => BinOp::Sub,
                AssignOp::Mul => BinOp::Mul,
                AssignOp::Div => BinOp::Div,
                AssignOp::Mod => BinOp::Mod,
                AssignOp::Pow => BinOp::Pow,
                AssignOp::Concat => BinOp::Concat,
                AssignOp::Coalesce => BinOp::Coalesce,
                _ => return self.not_yet("compound assignment", ""),
            };
            if let Expr::Index(..) = target
                && matches!(bin, BinOp::Coalesce)
            {
                return self.not_yet("??= on an array element", "");
            }
            let combined = Expr::Binary(bin, Box::new(target.clone()), Box::new(value.clone()));
            return self.assign(AssignOp::Assign, target, &combined);
        }
        match target {
            Expr::Var(n) if n != "this" => {
                self.check_reassignment(n)?;
                let x = self.expr(value)?;
                if matches!(x.ty, T::Opt(_) | T::Null | T::Value) {
                    self.narrowed.remove(n);
                } else {
                    self.narrowed.insert(n.clone());
                }
                let declared_ty = self.vars.get(n).cloned();
                let ty = match (&declared_ty, &x.ty) {
                    (None, t) => {
                        let t = if matches!(t, T::Null | T::Never) {
                            T::Value
                        } else {
                            t.clone()
                        };
                        self.vars.insert(n.clone(), t.clone());
                        t
                    }
                    (Some(d), t) => {
                        let joined = join(d, t);
                        if self.typing && &joined != d {
                            self.vars.insert(n.clone(), joined.clone());
                        }
                        joined
                    }
                };
                let value = self.convert(x, &ty)?;
                if self.declared.contains(n) {
                    self.mutated.insert(n.clone());
                    Some(pi::Stmt::Assign {
                        var: n.clone(),
                        value,
                    })
                } else {
                    self.declared.insert(n.clone());
                    // `mutable` is settled when the body is complete (`resolve_lets`).
                    Some(pi::Stmt::Let {
                        var: n.clone(),
                        mutable: false,
                        value,
                    })
                }
            }
            Expr::Prop { object, name, .. } if php::is_this(object) => {
                let Some(p) = self.class.prop(name).cloned() else {
                    return self.not_yet("dynamic property", format!("`$this->{name}`"));
                };
                if p.ty == T::Value
                    && let Some(hint) = &p.hint
                    && self.world.is_extended(hint)
                {
                    return self.not_yet("property of an external parent type", hint.clone());
                }
                let value = self.expr_as(value, &p.ty)?;
                self.this_mut = true;
                Some(pi::Stmt::SetProp {
                    field: pi::Member {
                        php: p.php.clone(),
                        name: p.rust.clone(),
                    },
                    value,
                })
            }
            Expr::Index(..) => {
                let v = self.expr(value)?;
                let value = self.to_value_owned(&v);
                let (keys, cur) = self.index_path(target)?;
                let place = self.write_place(cur)?;
                Some(pi::Stmt::SetPath { place, keys, value })
            }
            Expr::Array(items) => {
                let rhs = self.expr(value)?;
                let value = self.to_value_owned(&rhs);
                let mut out = Vec::new();
                for item in items {
                    if item.spread {
                        return self.not_yet("spread in list()", "");
                    }
                    let key = match &item.key {
                        Some(k) => {
                            let kx = self.expr(k)?;
                            Some(self.to_value_owned(&kx))
                        }
                        None => None,
                    };
                    let target = self.assign_value(&item.value)?;
                    out.push(pi::ListItem { key, target });
                }
                Some(pi::Stmt::List { value, items: out })
            }
            other => self.not_yet("assignment target", format!("{other:?}")),
        }
    }

    /// Where an element of a list destructuring goes.
    fn assign_value(&mut self, target: &Expr) -> Option<pi::ListTarget> {
        match target {
            Expr::Index(..) => {
                let (keys, cur) = self.index_path(target)?;
                let place = self.write_place(cur)?;
                Some(pi::ListTarget::Path { place, keys })
            }
            Expr::Var(n) => {
                self.check_reassignment(n)?;
                let ty = self.vars.get(n).cloned().unwrap_or(T::Value);
                self.check_object_input(&ty)?;
                self.vars.entry(n.clone()).or_insert(T::Value);
                self.mutated.insert(n.clone());
                let declare = self.declared.insert(n.clone());
                Some(pi::ListTarget::Var {
                    var: n.clone(),
                    ty: self.world.ir_ty(&ty),
                    strict: self.class.strict,
                    declare,
                })
            }
            other => self.not_yet("list() target", format!("{other:?}")),
        }
    }

    /// A condition: PHP's bool conversion of `e`.
    fn cond(&mut self, e: &Expr) -> Option<pi::Expr> {
        let x = self.expr(e)?;
        Some(self.truthy(&x))
    }

    /// `$a ?: $b` where `$a` (`value`) must be evaluated once (PHP reads it once, for its
    /// truthiness and as the result): the value is held, and both read what is held.
    fn elvis(&mut self, value: X, otherwise: &Expr) -> Option<X> {
        let held = X {
            node: self.nd(K::Bound, &value.ty),
            ty: value.ty.clone(),
            place: true,
        };
        let cond = self.truthy(&held);
        let b = self.expr(otherwise)?;
        let ty = join(&value.ty, &b.ty);
        let ty = if matches!(ty, T::Null) { T::Value } else { ty };
        let then = self.convert(held, &ty)?;
        let bc = self.convert(b, &ty)?;
        Some(self.mk(
            K::Elvis {
                value: Box::new(value.node),
                cond: Box::new(cond),
                then: Box::new(then),
                otherwise: Box::new(bc),
            },
            ty,
        ))
    }

    /// PHP's bool conversion of `x`.
    fn truthy(&self, x: &X) -> pi::Expr {
        self.nd(K::Truthy(bx(x)), &T::Bool)
    }

    /// `x` as an owned value (a place is copied; Copy types aren't).
    fn owned(&self, x: &X) -> pi::Expr {
        self.nd(K::Owned(bx(x)), &x.ty)
    }

    /// The operation `x` on untyped values, when it is one of integers: past 64 bits that gives
    /// PHP's float, which an `int` can't be.
    fn past_int(&self, x: &X) -> Option<pi::Expr> {
        let K::Rt { f, args } = &x.node.kind else {
            return None;
        };
        let f = match f {
            RtFn::IntAdd => RtFn::Add,
            RtFn::IntSub => RtFn::Sub,
            RtFn::IntMul => RtFn::Mul,
            _ => return None,
        };
        if !self.world.php_answers {
            return None;
        }
        let args = args.iter().flatten().cloned();
        let args = args.map(|a| Some(self.to_value(&xn(a, T::Int))));
        let args = args.collect();
        Some(self.nd(K::Rt { f, args }, &T::Value))
    }

    /// `x` as an untyped value, for a slot that only reads it.
    fn to_value(&self, x: &X) -> pi::Expr {
        if let Some(e) = self.past_int(x) {
            return e;
        }
        self.nd(
            K::ToValue {
                x: bx(x),
                read_only: true,
            },
            &T::Value,
        )
    }

    /// `x` as an untyped value of its own.
    fn to_value_owned(&self, x: &X) -> pi::Expr {
        if let Some(e) = self.past_int(x) {
            return e;
        }
        self.nd(
            K::ToValue {
                x: bx(x),
                read_only: false,
            },
            &T::Value,
        )
    }

    /// FromValue checks one concrete type, or the generated arms of a trait.
    /// Reject the conversion itself so a surrounding PHP catch cannot observe
    /// a TypeError that the source program would never have thrown.
    fn check_object_input(&mut self, ty: &T) -> Option<()> {
        let inner = match ty {
            T::Opt(t) => &**t,
            other => other,
        };
        if !self.typing
            && let T::Obj(class) = inner
            && !self.world.accepts_object_value(class)
        {
            return self.not_yet(
                "untyped value into a parent class or an incomplete interface",
                class.clone(),
            );
        }
        Some(())
    }

    /// `x` into a slot of type `want` (owned): PHP's checks for untyped values, int to float
    /// widening; anything else is a gap.
    fn convert(&mut self, x: X, want: &T) -> Option<pi::Expr> {
        if &x.ty == want {
            return Some(self.owned(&x));
        }
        match (&x.ty, want) {
            (T::Never, _) => Some(x.node),
            (_, T::Value) => Some(self.to_value_owned(&x)),
            (T::Int, T::Float) => Some(self.nd(K::Widen(bx(&x)), &T::Float)),
            (T::Null, T::Opt(_)) => Some(self.nd(K::Null, want)),
            (t, T::Opt(inner)) if t == &**inner => {
                Some(self.nd(K::SomeOf(Box::new(self.owned(&x))), want))
            }
            (T::Int, T::Opt(inner)) if **inner == T::Float => {
                let widened = self.nd(K::Widen(bx(&x)), &T::Float);
                Some(self.nd(K::SomeOf(Box::new(widened)), want))
            }
            (T::Value | T::Null, w) => {
                if x.ty == T::Value {
                    self.check_object_input(w)?;
                }
                let src = self.owned(&x);
                Some(self.nd(
                    K::FromValue {
                        x: Box::new(src),
                        strict: self.class.strict,
                    },
                    w,
                ))
            }
            (T::Obj(a), T::Obj(b)) if self.world.is_interface(b) => {
                let ok = self
                    .world
                    .class(a)
                    .is_some_and(|c| c.implements.contains(b));
                if ok {
                    Some(self.nd(K::Upcast(Box::new(self.owned(&x))), want))
                } else {
                    self.not_yet("object into an interface slot", format!("{a} -> {b}"))
                }
            }
            (T::Obj(a), T::Opt(inner))
                if matches!(&**inner, T::Obj(b) if self.world.is_interface(b)
                    && self.world.class(a).is_some_and(|c| c.implements.contains(b))) =>
            {
                let up = self.nd(K::Upcast(Box::new(self.owned(&x))), inner);
                Some(self.nd(K::SomeOf(Box::new(up)), want))
            }
            (got, want) => {
                let what = format!("{got:?} into {want:?}");
                if self.typing {
                    return Some(self.nd(K::Hole, want));
                }
                self.not_yet(
                    "value of another type into a typed slot (a TypeError in PHP)",
                    what,
                )
            }
        }
    }

    fn expr_as(&mut self, e: &Expr, want: &T) -> Option<pi::Expr> {
        let x = self.expr(e)?;
        self.convert(x, want)
    }

    /// An argument for a parameter of type `t`: objects by reference, scalars by value.
    fn arg_for(&mut self, e: &Expr, t: &T) -> Option<pi::Expr> {
        match t {
            T::Obj(c) if !self.world.is_enum(c) => {
                let x = self.expr(e)?;
                let mutable = self.world.mutable(c);
                let ok = match &x.ty {
                    T::Obj(got) => {
                        got == c
                            || (self.world.is_interface(c)
                                && self
                                    .world
                                    .class(got)
                                    .is_some_and(|k| k.implements.contains(c)))
                    }
                    T::Value if self.typing => true,
                    T::Value => {
                        self.check_object_input(t)?;
                        let strict = self.class.strict;
                        if self.world.is_interface(c) {
                            if mutable {
                                return self.not_yet(
                                    "untyped value passed as an interface whose methods mutate it",
                                    c.clone(),
                                );
                            }
                            let built = self.nd(K::FromValue { x: bx(&x), strict }, t);
                            return Some(self.nd(K::DerefRef(Box::new(built)), t));
                        }
                        let checked = self.nd(K::FromValue { x: bx(&x), strict }, t);
                        return Some(self.nd(
                            K::Ref {
                                x: Box::new(checked),
                                mutable,
                                reborrow: false,
                            },
                            t,
                        ));
                    }
                    _ => false,
                };
                if !ok {
                    if self.typing {
                        return Some(self.nd(K::Hole, t));
                    }
                    return self.not_yet("argument of another type", format!("{:?} for {c}", x.ty));
                }
                // A parameter (or `$this`) already is a reference: reborrow it.
                let is_ref = match e {
                    Expr::Var(n) if n == "this" => self.kind != CtxKind::Constructor,
                    Expr::Var(n) => self.params.contains(n),
                    _ => false,
                };
                if mutable {
                    self.borrow_mut(e)?;
                }
                Some(self.nd(
                    K::Ref {
                        x: bx(&x),
                        mutable,
                        reborrow: is_ref,
                    },
                    t,
                ))
            }
            T::Opt(inner) if matches!(**inner, T::Obj(ref c) if !self.world.is_enum(c)) => {
                let x = self.expr(e)?;
                if matches!(&**inner, T::Obj(c) if self.world.mutable(c))
                    && !matches!(x.ty, T::Null)
                {
                    return self.not_yet("nullable mutable object argument", format!("{t:?}"));
                }
                match &x.ty {
                    T::Null | T::Obj(_) | T::Opt(_) => Some(self.nd(K::OptRef(bx(&x)), t)),
                    _ => self.not_yet("nullable object argument", ""),
                }
            }
            other => self.expr_as(e, other),
        }
    }

    /// Mutating a property borrows the complete chain, including its root.
    fn borrow_mut(&mut self, e: &Expr) -> Option<()> {
        let Some(root) = object_root(e) else {
            // A fresh temporary is already owned. A conditional or an array
            // element would instead change an unrelated copy of its value.
            return match e {
                Expr::New { .. } | Expr::MethodCall { .. } | Expr::StaticCall { .. } => Some(()),
                _ => self.not_yet("mutable object without a stable binding", ""),
            };
        };
        if root == "this" {
            self.this_mut = true;
        } else if self.params.contains(root) {
            if !matches!(self.vars.get(root), Some(T::Obj(c)) if self.world.mutable(c)) {
                return self.not_yet(
                    "mutation through a shared object parameter",
                    format!("`${root}`"),
                );
            }
        } else if self.narrowed.contains(root) && matches!(self.vars.get(root), Some(T::Opt(_))) {
            return self.not_yet("mutation of a narrowed object copy", format!("`${root}`"));
        } else {
            self.mutated.insert(root.to_owned());
        }
        Some(())
    }

    /// The arguments of a call to `m` (named arguments and defaults resolved).
    fn call_args(
        &mut self,
        callee: &ClassInfo,
        m: &MethodInfo,
        args: &[php::Arg],
    ) -> Option<Vec<pi::Expr>> {
        self.checked_args(callee, m, args, None)
    }

    fn checked_args(
        &mut self,
        callee: &ClassInfo,
        m: &MethodInfo,
        args: &[php::Arg],
        receiver: Option<&Expr>,
    ) -> Option<Vec<pi::Expr>> {
        let mut slots: Vec<Option<&Expr>> = vec![None; m.params.len()];
        let mut pos = 0;
        for a in args {
            if a.spread {
                return self.not_yet("spread argument", "");
            }
            match &a.name {
                Some(n) => match m.params.iter().position(|p| &p.php == n) {
                    Some(i) => slots[i] = Some(&a.value),
                    None => {
                        return self.not_yet("unknown named argument", n.clone());
                    }
                },
                None => {
                    if pos >= slots.len() {
                        return self.not_yet("extra argument", format!("{}()", m.php));
                    }
                    slots[pos] = Some(&a.value);
                    pos += 1;
                }
            }
        }
        // An object reference lives until the call returns. A mutable borrow
        // cannot also be the receiver, another reference, or a later read.
        let receiver = receiver.and_then(object_root);
        let mut check_value_call = None;
        for (i, (&slot, p)) in slots.iter().zip(&m.params).enumerate() {
            let Some(root) = slot.and_then(object_root) else {
                continue;
            };
            let T::Obj(class) = &p.ty else {
                continue;
            };
            if self.world.is_enum(class) {
                continue;
            }
            let mutable = self.world.mutable(class);
            if receiver == Some(root) && (mutable || m.mut_self) {
                return self.not_yet(
                    "overlapping object receiver and argument",
                    format!("`${root}` in `{}()`", m.php),
                );
            }
            if !mutable {
                continue;
            }
            for (j, other) in slots.iter().enumerate() {
                let Some(other) = other else { continue };
                if i == j || (j < i && !matches!(m.params[j].ty, T::Obj(_) | T::Opt(_))) {
                    continue;
                }
                let mut shared = false;
                php::visit_expr(other, &mut |e| {
                    shared |= matches!(e, Expr::Var(n) if n == root);
                });
                if shared {
                    if i < j
                        && matches!(other, Expr::StaticCall { .. })
                        && args.iter().all(|a| a.name.is_none())
                    {
                        // Check the actual borrows and return type after conversion.
                        check_value_call = Some((root, j));
                        continue;
                    }
                    return self.not_yet(
                        "overlapping mutable object arguments",
                        format!("`${root}` in `{}()`", m.php),
                    );
                }
            }
        }
        let mut out = Vec::new();
        for (i, p) in m.params.iter().enumerate() {
            match slots[i] {
                Some(e) => out.push(self.arg_for(e, &p.ty)?),
                None => match &p.default {
                    Some(d) => {
                        // Defaults are evaluated in the callee's class.
                        let mut t = Tr::new(self.world, callee, None, CtxKind::Static);
                        t.typing = self.typing;
                        let code = t.arg_for(d, &p.ty);
                        self.gaps.extend(t.gaps);
                        out.push(nk(
                            self.world,
                            K::Scoped {
                                module: callee.module.clone(),
                                x: Box::new(code?),
                            },
                            &p.ty,
                        ));
                    }
                    None => {
                        return self
                            .not_yet("missing argument", format!("`${}` of {}()", p.php, m.php));
                    }
                },
            }
        }
        if let Some((root, index)) = check_value_call
            && prepared_value_call(&out) != Some(index)
        {
            return self.not_yet(
                "overlapping mutable object arguments",
                format!("`${root}` in `{}()`", m.php),
            );
        }
        Some(out)
    }

    /// `app($class)` (or `resolve()`) whose class string is computed, returned into a slot of
    /// interface `I` (generators v0.10): Laravel's container builds the class the string names
    /// (PHP's class names are case-insensitive, a leading `\` is allowed), and the return type
    /// checks it. The classes that can pass the check are `I`'s concrete implementors among the
    /// app's classes, each built as the container builds it (no constructor arguments, no
    /// closure binding); another app class is PHP's `TypeError` on the return, any other string
    /// the container's "Target class [..] does not exist.".
    fn container_dispatch(&mut self, arg: &Expr, ret: &T) -> Option<pi::Expr> {
        let (iface, nullable) = match ret {
            T::Obj(c) if self.world.is_interface(c) => (c.clone(), false),
            T::Opt(inner) => match &**inner {
                T::Obj(c) if self.world.is_interface(c) => (c.clone(), true),
                _ => {
                    return self.not_yet(
                        "container resolution of a computed class",
                        "into a slot that isn't an interface",
                    );
                }
            },
            _ => {
                return self.not_yet(
                    "container resolution of a computed class",
                    "into a slot that isn't an interface",
                );
            }
        };
        self.check_object_input(ret)?;
        let x = self.expr(arg)?;
        let name = match &x.ty {
            T::Str => self.owned(&x),
            T::Value => {
                let v = self.to_value_owned(&x);
                self.nd(
                    K::FromValue {
                        x: Box::new(v),
                        strict: true,
                    },
                    &T::Str,
                )
            }
            other => {
                return self.not_yet(
                    "container resolution of a computed class",
                    format!("the class is a {other:?}"),
                );
            }
        };
        let world = self.world;
        let mut arms = Vec::new();
        for k in world.implementors(&iface) {
            if let Some(b) = world.bindings.get(&k.fqn).and_then(|bs| {
                bs.iter()
                    .find(|b| b.closure || b.concrete.as_deref().is_some_and(|c| c != k.fqn))
            }) {
                return self.not_yet(
                    "container resolution of a computed class",
                    format!(
                        "`{}` is bound to {} ({}): the container wouldn't build the class itself",
                        k.fqn,
                        if b.closure {
                            "a closure".to_owned()
                        } else {
                            format!("`{}`", b.concrete.clone().unwrap_or_default())
                        },
                        b.source
                    ),
                );
            }
            if let Some(ctor) = k.method("__construct")
                && ctor.params.iter().any(|p| p.default.is_none())
            {
                return self.not_yet(
                    "container resolution of a computed class",
                    format!(
                        "`{}::__construct` takes arguments the container would resolve ({}:{})",
                        k.fqn, k.file, ctor.func.line
                    ),
                );
            }
            arms.push((k.fqn.to_ascii_lowercase(), world.cref(&k.fqn)));
        }
        let method = self.method.map_or(String::new(), |m| m.php.clone());
        let iface_shown = if nullable {
            format!("?{iface}")
        } else {
            iface.clone()
        };
        let others: Vec<String> = world
            .app_classes
            .iter()
            .filter(|c| !world.implementors(&iface).iter().any(|k| &k.fqn == *c))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        // PHP names the class that declares the method, not one that inherits it.
        let class = self.class_ref("self");
        let type_error = format!(
            "{class}::{method}(): Return value must be of type {iface_shown}, {{}} returned"
        );
        Some(self.nd(
            K::ContainerBuild(Box::new(pi::ContainerBuild {
                name,
                arms,
                nullable,
                others,
                type_error,
            })),
            ret,
        ))
    }

    fn class_ref(&self, name: &str) -> String {
        match name.to_ascii_lowercase().as_str() {
            "self" => self
                .method
                .and_then(|m| m.declared.as_ref())
                .map_or_else(|| self.class.fqn.clone(), |(d, _)| d.clone()),
            "static" => self.class.fqn.clone(),
            _ => name.to_owned(),
        }
    }

    fn expr(&mut self, e: &Expr) -> Option<X> {
        if let Some(x) = self.overrides.get(&(e as *const Expr as usize)) {
            return Some(x.clone());
        }
        let mut x = self.expr_inner(e);
        if !self.typing
            && let Some(result) = x.as_mut()
            && let Some(place) = nested_borrow_conflict(self.world, &mut result.node)
        {
            return self.not_yet("nested mutation of a borrowed object", place);
        }
        if x.is_none() && self.gaps.is_empty() && !self.typing {
            self.not_yet::<()>("expression", format!("{e:?}"));
        }
        x
    }

    fn expr_inner(&mut self, e: &Expr) -> Option<X> {
        match e {
            Expr::Str(s) => Some(self.mk(K::Str(s.clone()), T::Str)),
            Expr::Int(i) => Some(self.mk(K::Int(*i), T::Int)),
            Expr::Float(f) => Some(self.mk(K::Float(*f), T::Float)),
            Expr::Bool(b) => Some(self.mk(K::Bool(*b), T::Bool)),
            Expr::Null => Some(self.mk(K::Null, T::Null)),
            Expr::Interp(parts) => {
                let mut ps = Vec::new();
                for p in parts {
                    let x = self.expr(p)?;
                    ps.push(Some(self.string_of(&x)?));
                }
                Some(self.mk(
                    K::Rt {
                        f: RtFn::Concat,
                        args: ps,
                    },
                    T::Str,
                ))
            }
            Expr::Array(items) => {
                let mut parts = Vec::new();
                for it in items {
                    if it.spread {
                        return self.not_yet("spread in an array literal", "");
                    }
                    let v = self.expr(&it.value)?;
                    let v = self.to_value_owned(&v);
                    let k = match &it.key {
                        Some(k) => {
                            let kx = self.expr(k)?;
                            Some(self.to_value_owned(&kx))
                        }
                        None => None,
                    };
                    parts.push((k, v));
                }
                Some(self.mk(K::ArrayLit(parts), T::Value))
            }
            Expr::Var(n) if n == "this" => {
                if self.kind == CtxKind::Static {
                    return self.not_yet("$this in a static method", "");
                }
                Some(self.mk(K::This, T::Obj(self.class.fqn.clone())))
            }
            Expr::Var(n) => match self.vars.get(n) {
                Some(T::Opt(inner))
                    if self.narrowed.contains(n)
                        && !matches!(&**inner, T::Obj(c) if self.world.mutable(c)) =>
                {
                    let var = self.nd(K::Var(n.clone()), &T::Opt(inner.clone()));
                    Some(self.mk(K::NonNull(Box::new(var)), (**inner).clone()))
                }
                Some(t) => Some(self.mk(K::Var(n.clone()), t.clone())),
                None => {
                    if self.typing {
                        return Some(self.mk(K::Var(n.clone()), T::Value));
                    }
                    self.not_yet("undefined variable", format!("`${n}`"))
                }
            },
            Expr::ClassName(c) => Some(self.mk(K::Str(c.clone()), T::Str)),
            Expr::ClassConst(class, name) => {
                let class = self.class_ref(class);
                let Some(k) = self.world.class(&class) else {
                    return self.not_yet(
                        "constant of a class that isn't a service",
                        format!("{class}::{name}"),
                    );
                };
                if k.kind == CKind::Enum && k.cases.iter().any(|(n, _)| n == name) {
                    return Some(self.mk(
                        K::EnumCase {
                            class: self.world.cref(&k.fqn),
                            case: name.clone(),
                        },
                        T::Obj(class),
                    ));
                }
                let (_, value, _) = k.consts.iter().find(|(n, _, _)| n == name)?.clone();
                let cref = self.world.cref(&k.fqn);
                let (kind, ty) = match const_scalar(&value) {
                    Some((pi::ScalarLit::Str(_), _)) => (pi::ConstKind::Str, T::Str),
                    Some((pi::ScalarLit::Int(_), _)) => (pi::ConstKind::Scalar, T::Int),
                    Some((pi::ScalarLit::Float(_), _)) => (pi::ConstKind::Scalar, T::Float),
                    Some((pi::ScalarLit::Bool(_), _)) => (pi::ConstKind::Scalar, T::Bool),
                    None => (pi::ConstKind::Array, T::Value),
                };
                Some(self.mk(
                    K::ClassConst {
                        class: cref,
                        name: name.clone(),
                        kind,
                    },
                    ty,
                ))
            }
            Expr::Const(name) => self.constant(name),
            Expr::Call(name, args) => self.call(name, args),
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe,
            } => {
                if *nullsafe {
                    return self.nullsafe_call(object, method, args);
                }
                // `Carbon::now()->getTimestamp()`, `now()->getTimestamp()`.
                let is_now = match &**object {
                    Expr::StaticCall {
                        class, method: m, ..
                    } => {
                        (class.ends_with("Carbon") || class.ends_with("Date"))
                            && m.eq_ignore_ascii_case("now")
                    }
                    Expr::Call(n, a) => n == "now" && a.is_empty(),
                    _ => false,
                };
                if is_now && method.eq_ignore_ascii_case("getTimestamp") {
                    return Some(self.mk(
                        K::Rt {
                            f: RtFn::NowTimestamp,
                            args: Vec::new(),
                        },
                        T::Int,
                    ));
                }
                let obj = self.expr(object)?;
                let T::Obj(cls) = obj.ty.clone() else {
                    if self.typing {
                        return Some(self.mk(K::Hole, T::Value));
                    }
                    return self.not_yet(
                        "method call on an untyped value",
                        format!("->{method}() on {:?}", obj.ty),
                    );
                };
                let Some(k) = self.world.class(&cls) else {
                    return self.not_yet("method of a class that isn't a service", cls);
                };
                let Some(m) = k.method(method) else {
                    return self.not_yet("undefined method", format!("{cls}::{method}"));
                };
                if m.is_static {
                    let args = self.call_args(k, m, args)?;
                    return Some(self.mk(
                        K::StaticCall {
                            class: self.world.cref(&k.fqn),
                            method: member_of(m),
                            args,
                        },
                        m.ret.clone(),
                    ));
                }
                if m.mut_self {
                    self.borrow_mut(object)?;
                }
                let args = self.checked_args(k, m, args, Some(object))?;
                Some(self.mk(
                    K::MethodCall {
                        object: Box::new(obj.node),
                        method: member_of(m),
                        args,
                    },
                    m.ret.clone(),
                ))
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } => {
                let class = self.class_ref(class);
                match self.world.class(&class) {
                    Some(k) => {
                        if k.kind == CKind::Enum {
                            let lower = method.to_ascii_lowercase();
                            if matches!(lower.as_str(), "from" | "tryfrom") {
                                // PHP's own methods refuse an argument they don't have.
                                if args.len() != 1 || !args[0].plain() {
                                    return self.not_yet(
                                        "arguments of an enum's own method",
                                        format!("{class}::{method}()"),
                                    );
                                }
                                let v = self.expr(args.first().map(|a| &a.value)?)?;
                                let v = self.to_value_owned(&v);
                                let cref = self.world.cref(&k.fqn);
                                return Some(if lower == "from" {
                                    self.mk(
                                        K::EnumFrom {
                                            class: cref,
                                            value: Box::new(v),
                                            try_from: false,
                                        },
                                        T::Obj(class),
                                    )
                                } else {
                                    // `?Enum` (v0.12): its methods stay callable through `?->`.
                                    self.mk(
                                        K::EnumFrom {
                                            class: cref,
                                            value: Box::new(v),
                                            try_from: true,
                                        },
                                        T::Opt(Box::new(T::Obj(class))),
                                    )
                                });
                            }
                        }
                        let Some(m) = k.method(method) else {
                            return self.not_yet("undefined method", format!("{class}::{method}"));
                        };
                        if !m.is_static {
                            return self
                                .not_yet("non-static method called statically", method.clone());
                        }
                        let args = self.call_args(k, m, args)?;
                        Some(self.mk(
                            K::StaticCall {
                                class: self.world.cref(&k.fqn),
                                method: member_of(m),
                                args,
                            },
                            m.ret.clone(),
                        ))
                    }
                    None if class == "Illuminate\\Support\\Arr" && method == "except" => {
                        self.arr_except(args)
                    }
                    None => self.foreign_static(&class, method),
                }
            }
            Expr::Prop {
                object,
                name,
                nullsafe,
            } => {
                if *nullsafe {
                    return self.not_yet("nullsafe property read", name.clone());
                }
                let obj = self.expr(object)?;
                let T::Obj(cls) = obj.ty.clone() else {
                    if self.typing {
                        return Some(self.mk(K::Hole, T::Value));
                    }
                    return self.not_yet("property of an untyped value", name.clone());
                };
                let k = self.world.class(&cls)?;
                if k.kind == CKind::Enum && name == "value" && k.backing.is_some() {
                    let ty = if k.backing.as_deref() == Some("int") {
                        T::Int
                    } else {
                        T::Str
                    };
                    return Some(self.mk(K::EnumValue(Box::new(obj.node)), ty));
                }
                let Some(p) = k.prop(name) else {
                    return self.not_yet("undefined or dynamic property", format!("{cls}->{name}"));
                };
                if !p.public && cls != self.class.fqn {
                    return self.not_yet("private property of another class", name.clone());
                }
                Some(self.mk(
                    K::Prop {
                        object: Box::new(obj.node),
                        field: pi::Member {
                            php: p.php.clone(),
                            name: p.rust.clone(),
                        },
                    },
                    p.ty.clone(),
                ))
            }
            Expr::StaticProp { class, name } => {
                self.not_yet("static property", format!("{class}::${name}"))
            }
            Expr::Index(base, Some(k)) => {
                let b = self.expr(base)?;
                let k = self.expr(k)?;
                let (bv, kv) = (self.to_value(&b), self.to_value(&k));
                Some(self.mk(
                    K::Rt {
                        f: RtFn::Get,
                        args: vec![Some(bv), Some(kv)],
                    },
                    T::Value,
                ))
            }
            Expr::Index(_, None) => self.not_yet("[] read", ""),
            Expr::New { class, args } => {
                let Some(k) = self.world.class(class) else {
                    return self.not_yet("new of a class that isn't a service", class.clone());
                };
                if k.kind != CKind::Class {
                    return self.not_yet("new of an interface or enum", class.clone());
                }
                let ctor = ctor_info(k, k.method("__construct"));
                let args = self.call_args(k, &ctor, args)?;
                Some(self.mk(
                    K::New {
                        class: self.world.cref(&k.fqn),
                        args,
                    },
                    T::Obj(class.clone()),
                ))
            }
            Expr::Binary(op, l, r) => self.binary(*op, l, r),
            Expr::Unary(op, inner) => self.unary(*op, inner),
            Expr::Assign { .. } => self.not_yet("assignment inside an expression", ""),
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let c = self.expr(cond)?;
                if then.is_none() && !rereads_as_once(&c) {
                    return self.elvis(c, otherwise);
                }
                let cond_node = self.truthy(&c);
                let a = match then {
                    Some(t) => self.expr(t)?,
                    // A place or a literal: reading it again reads the same value.
                    None => c.clone(),
                };
                let b = self.expr(otherwise)?;
                let ty = join(&a.ty, &b.ty);
                let ty = if matches!(ty, T::Null) { T::Value } else { ty };
                let ac = self.convert(a, &ty)?;
                let bc = self.convert(b, &ty)?;
                Some(self.mk(
                    K::Ternary {
                        cond: Box::new(cond_node),
                        then: Box::new(ac),
                        otherwise: Box::new(bc),
                    },
                    ty,
                ))
            }
            Expr::Closure(_) => self.not_yet("closure outside array_map/array_filter", ""),
            Expr::Isset(items) => {
                let mut parts = Vec::new();
                for it in items {
                    parts.push(self.opt_read(it)?);
                }
                Some(self.mk(K::Isset(parts), T::Bool))
            }
            Expr::Empty(inner) => {
                let opt = self.opt_read(inner)?;
                Some(self.mk(K::Empty(Box::new(opt)), T::Bool))
            }
            Expr::Match { subject, arms } => self.match_expr(subject, arms),
            Expr::Throw(inner) => {
                let t = self.throw(inner)?;
                Some(self.mk(K::Throw(Box::new(t)), T::Never))
            }
            Expr::VarCall(name, _) => {
                let line = self.line;
                self.gap(
                    line,
                    GapClass::Dynamic,
                    "variable function call",
                    format!("`${name}(...)` calls whatever the variable holds at run time"),
                );
                None
            }
            Expr::VarStaticCall { var, method, .. } => {
                let line = self.line;
                self.gap(
                    line,
                    GapClass::Dynamic,
                    "dynamic static call",
                    format!(
                        "`${var}::{method}()` calls a method of whatever class the variable names"
                    ),
                );
                None
            }
            Expr::Unsupported(kind) => {
                let class = match kind.as_str() {
                    "variable variable"
                    | "dynamic function call"
                    | "dynamic method call"
                    | "dynamic static call"
                    | "dynamic property"
                    | "dynamic static property"
                    | "dynamic class constant"
                    | "dynamic new"
                    | "eval" => GapClass::Dynamic,
                    _ => GapClass::NotYet,
                };
                let line = self.line;
                self.gap(line, class, kind, String::new());
                None
            }
        }
    }

    /// The value of an isset-able expression, as `Option<Value>` (missing or null: `None`).
    /// `$x?->method(..)` (v0.12): on an object that may be null (`?Class`, an enum's
    /// `tryFrom()`), the call when there is one, else null; PHP evaluates the arguments only
    /// then, so they sit inside the `Some` arm. On an object that can't be null it is the plain
    /// call; on an untyped value it stays a gap.
    fn nullsafe_call(&mut self, object: &Expr, method: &str, args: &[php::Arg]) -> Option<X> {
        let obj = self.expr(object)?;
        let cls = match &obj.ty {
            T::Obj(_) => {
                let plain = Expr::MethodCall {
                    object: Box::new(object.clone()),
                    method: method.to_owned(),
                    args: args.to_vec(),
                    nullsafe: false,
                };
                return self.expr(&plain);
            }
            T::Null => return Some(self.mk(K::Null, T::Value)),
            T::Opt(inner) => match &**inner {
                T::Obj(c) => c.clone(),
                _ => return self.not_yet("nullsafe method call", method.to_owned()),
            },
            _ => return self.not_yet("nullsafe method call", method.to_owned()),
        };
        let Some(k) = self.world.class(&cls) else {
            return self.not_yet("method of a class that isn't a service", cls);
        };
        let Some(m) = k.method(method) else {
            return self.not_yet("undefined method", format!("{cls}::{method}"));
        };
        if m.is_static || m.mut_self || self.world.is_interface(&cls) {
            return self.not_yet("nullsafe call of this method", format!("{cls}::{method}"));
        }
        let call_args = self.checked_args(k, m, args, Some(object))?;
        let ret = m.ret.clone();
        let ty = match &ret {
            T::Void => T::Void,
            T::Value | T::Null => T::Value,
            T::Opt(_) => ret.clone(),
            other => T::Opt(Box::new(other.clone())),
        };
        let ret = self.world.ir_ty(&ret);
        Some(self.mk(
            K::NullsafeCall {
                object: Box::new(obj.node),
                method: member_of(m),
                args: call_args,
                ret,
            },
            ty,
        ))
    }

    fn opt_read(&mut self, e: &Expr) -> Option<pi::OptRead> {
        match e {
            Expr::Index(base, Some(k)) => {
                let b = match &**base {
                    Expr::Index(..) => pi::OptBase::Nested(Box::new(self.opt_read(base)?)),
                    other => {
                        let x = self.expr(other)?;
                        pi::OptBase::Value(Box::new(self.to_value(&x)))
                    }
                };
                let k = self.expr(k)?;
                let key = self.to_value(&k);
                Some(pi::OptRead::Index {
                    base: Box::new(b),
                    key,
                })
            }
            other => {
                let x = self.expr(other)?;
                Some(match &x.ty {
                    T::Value | T::Null => pi::OptRead::Value {
                        x: self.owned(&x),
                        null_is_missing: true,
                    },
                    T::Opt(_) => pi::OptRead::Value {
                        x: self.to_value_owned(&x),
                        null_is_missing: true,
                    },
                    _ => pi::OptRead::Value {
                        x: self.to_value_owned(&x),
                        null_is_missing: false,
                    },
                })
            }
        }
    }

    /// PHP's string conversion of `x`.
    fn string_of(&mut self, x: &X) -> Option<pi::Expr> {
        if let T::Obj(c) = &x.ty {
            return self.not_yet("object to string", c.clone());
        }
        Some(self.nd(K::ToStr(bx(x)), &T::Str))
    }

    fn constant(&mut self, name: &str) -> Option<X> {
        let (kind, ty) = match name {
            "PHP_INT_MAX" => (K::Const(pi::PhpConst::IntMax), T::Int),
            "PHP_INT_MIN" => (K::Const(pi::PhpConst::IntMin), T::Int),
            "PHP_INT_SIZE" => (K::Int(8), T::Int),
            "PHP_FLOAT_EPSILON" => (K::Const(pi::PhpConst::FloatEpsilon), T::Float),
            "PHP_FLOAT_MAX" => (K::Const(pi::PhpConst::FloatMax), T::Float),
            "PHP_EOL" => (K::Str("\n".to_owned()), T::Str),
            "M_PI" => (K::Const(pi::PhpConst::Pi), T::Float),
            "INF" => (K::Float(f64::INFINITY), T::Float),
            "NAN" => (K::Float(f64::NAN), T::Float),
            "MT_RAND_MT19937" => (K::Const(pi::PhpConst::MtRandMt19937), T::Int),
            "MT_RAND_PHP" => (K::Const(pi::PhpConst::MtRandPhp), T::Int),
            "STR_PAD_RIGHT" => (K::Int(1), T::Int),
            "STR_PAD_LEFT" => (K::Int(0), T::Int),
            "STR_PAD_BOTH" => (K::Int(2), T::Int),
            "PHP_ROUND_HALF_UP" => (K::Int(1), T::Int),
            n if n.starts_with("JSON_") => {
                let v = match n {
                    "JSON_HEX_TAG" => 1,
                    "JSON_HEX_AMP" => 2,
                    "JSON_HEX_APOS" => 4,
                    "JSON_HEX_QUOT" => 8,
                    "JSON_FORCE_OBJECT" => 16,
                    "JSON_UNESCAPED_SLASHES" => 64,
                    "JSON_PRETTY_PRINT" => 128,
                    "JSON_UNESCAPED_UNICODE" => 256,
                    "JSON_PRESERVE_ZERO_FRACTION" => 1024,
                    "JSON_UNESCAPED_LINE_TERMINATORS" => 2048,
                    "JSON_THROW_ON_ERROR" => 4_194_304,
                    _ => return self.not_yet("JSON flag", n.to_owned()),
                };
                (K::Int(v), T::Int)
            }
            other => return self.not_yet("global constant", other.to_owned()),
        };
        Some(self.mk(kind, ty))
    }

    fn foreign_static(&mut self, class: &str, method: &str) -> Option<X> {
        let what = format!("{class}::{method}()");
        let resolved = if class.eq_ignore_ascii_case("parent") {
            self.class
                .extends
                .clone()
                .unwrap_or_else(|| class.to_owned())
        } else {
            class.to_owned()
        };
        let class = resolved.as_str();
        if self.world.app_classes.contains(class) && !self.world.models.contains(class) {
            return self.not_yet(
                "app class that isn't translated as a service",
                format!("{what} (`{class}`)"),
            );
        }
        if self.world.models.contains(class) {
            return self.not_yet("Eloquent query in a service", what);
        }
        if class.starts_with("Illuminate\\") || class.starts_with("Carbon\\") {
            return self.not_yet("Laravel API in a service", what);
        }
        if class.starts_with("App\\") || class.starts_with("Modules\\") {
            return self.not_yet("app class that isn't translated as a service", what);
        }
        let line = self.line;
        self.gap(
            line,
            GapClass::ThirdParty,
            "third-party class",
            format!("`{what}`: the class isn't the app's"),
        );
        None
    }

    fn match_expr(&mut self, subject: &Expr, arms: &[php::MatchArm]) -> Option<X> {
        let s = self.expr(subject)?;
        let subject = self.to_value_owned(&s);
        let mut xs: Vec<(Vec<pi::Expr>, X)> = Vec::new();
        let mut default = None;
        for a in arms {
            let v = self.expr(&a.value)?;
            match &a.conditions {
                None => default = Some(v),
                Some(conds) => {
                    let mut cs = Vec::new();
                    for c in conds {
                        let cx = self.expr(c)?;
                        cs.push(self.to_value_owned(&cx));
                    }
                    xs.push((cs, v));
                }
            }
        }
        let mut ty = T::Never;
        for (_, v) in &xs {
            ty = if ty == T::Never {
                v.ty.clone()
            } else {
                join(&ty, &v.ty)
            };
        }
        if let Some(d) = &default {
            ty = if ty == T::Never {
                d.ty.clone()
            } else {
                join(&ty, &d.ty)
            };
        }
        if matches!(ty, T::Null) {
            ty = T::Value;
        }
        let mut out = Vec::new();
        for (cs, v) in xs {
            let vc = self.convert(v, &ty)?;
            out.push((cs, vc));
        }
        let default = match default {
            Some(d) => Some(self.convert(d, &ty)?),
            None => None,
        };
        Some(self.mk(
            K::Match(Box::new(pi::Match {
                subject,
                arms: out,
                default,
            })),
            ty,
        ))
    }

    fn unary(&mut self, op: UnOp, inner: &Expr) -> Option<X> {
        let x = self.expr(inner)?;
        Some(match op {
            UnOp::Not => self.mk(K::Not(Box::new(self.truthy(&x))), T::Bool),
            UnOp::Neg => match x.ty {
                T::Int => {
                    let zero = self.nd(K::RawInt(0), &T::Int);
                    self.mk(
                        K::Rt {
                            f: RtFn::IntSub,
                            args: vec![Some(zero), Some(x.node.clone())],
                        },
                        T::Int,
                    )
                }
                T::Float => self.mk(K::FloatNeg(bx(&x)), T::Float),
                _ => self.mk(
                    K::Rt {
                        f: RtFn::Neg,
                        args: vec![Some(self.to_value(&x))],
                    },
                    T::Value,
                ),
            },
            UnOp::Plus => match x.ty {
                T::Int | T::Float => x,
                _ => {
                    let one = self.nd(K::RawInt(1), &T::Int);
                    let one = self.nd(K::IntValue(Box::new(one)), &T::Value);
                    self.mk(
                        K::Rt {
                            f: RtFn::Mul,
                            args: vec![Some(self.to_value(&x)), Some(one)],
                        },
                        T::Value,
                    )
                }
            },
            UnOp::BitNot => match x.ty {
                T::Int => self.mk(K::BitNot(bx(&x)), T::Int),
                _ => return self.not_yet("~ on a non-integer", ""),
            },
            UnOp::CastInt => match x.ty {
                T::Int => x,
                T::Float => self.mk(
                    K::Rt {
                        f: RtFn::FloatToInt,
                        args: vec![Some(x.node.clone())],
                    },
                    T::Int,
                ),
                T::Bool => self.mk(K::IntFrom(bx(&x)), T::Int),
                _ => self.mk(
                    K::Rt {
                        f: RtFn::ToInt,
                        args: vec![Some(self.to_value(&x))],
                    },
                    T::Int,
                ),
            },
            UnOp::CastFloat => match x.ty {
                T::Float => x,
                T::Int => self.mk(K::Widen(bx(&x)), T::Float),
                _ => self.mk(
                    K::Rt {
                        f: RtFn::ToFloat,
                        args: vec![Some(self.to_value(&x))],
                    },
                    T::Float,
                ),
            },
            UnOp::CastString => {
                let s = self.string_of(&x)?;
                xn(s, T::Str)
            }
            UnOp::CastBool => xn(self.truthy(&x), T::Bool),
            UnOp::CastArray => self.mk(
                K::Rt {
                    f: RtFn::ToArray,
                    args: vec![Some(self.to_value(&x))],
                },
                T::Value,
            ),
            UnOp::Silence => return self.not_yet("@ (error suppression)", ""),
            UnOp::Reference => return self.not_yet("reference", ""),
            // `++$i` / `$i++` on an integer variable (v0.12): the statement's assignment, then
            // the new (pre) or the old (post) value. PHP evaluates it where it stands, so `&&`
            // and `||` still skip it.
            UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec
                if matches!(inner, Expr::Var(_)) && x.ty == T::Int && x.place =>
            {
                let by = if matches!(op, UnOp::PreInc | UnOp::PostInc) {
                    AssignOp::Add
                } else {
                    AssignOp::Sub
                };
                let st = self.assign(by, inner, &Expr::Int(1))?;
                self.mk(
                    K::IncDec {
                        pre: matches!(op, UnOp::PreInc | UnOp::PreDec),
                        assign: Box::new(st),
                        read: bx(&x),
                    },
                    T::Int,
                )
            }
            UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec => {
                return self.not_yet("increment inside an expression", "");
            }
            UnOp::CastObject | UnOp::CastOther => return self.not_yet("object cast", ""),
        })
    }

    /// `e`, negated when `neg` (`!==`, `!=`).
    fn not_if(&self, neg: bool, e: pi::Expr) -> pi::Expr {
        if neg {
            self.nd(K::Not(Box::new(e)), &T::Bool)
        } else {
            e
        }
    }

    /// `a == b` of values the translator typed the same way.
    fn cmp_eq(&self, a: pi::Expr, b: pi::Expr) -> pi::Expr {
        self.nd(
            K::Cmp {
                op: pi::CmpOp::Eq,
                a: Box::new(a),
                b: Box::new(b),
            },
            &T::Bool,
        )
    }

    /// A strict null check observes only presence. For a proven field
    /// getter, read the field once in its own module without returning
    /// a copy. Other calls still need the method's full translation.
    fn null_operand(&self, x: &X) -> Box<pi::Expr> {
        if let K::MethodCall {
            object,
            method,
            args,
        } = &x.node.kind
            && args.is_empty()
            && let pi::Ty::Obj(class) = &object.ty
            && class.module == self.class.module
            && let Some(field) = self.world.null_fields.get(&key(&class.fqn, &method.php))
        {
            return Box::new(self.nd(
                K::Prop {
                    object: object.clone(),
                    field: field.clone(),
                },
                &x.ty,
            ));
        }
        bx(x)
    }

    /// `x` as a float operand: an int is widened.
    fn as_f64(&self, x: &X) -> pi::Expr {
        match x.ty {
            T::Int => self.nd(K::Widen(bx(x)), &T::Float),
            _ => x.node.clone(),
        }
    }

    /// A runtime function of `x` and `y` as untyped values.
    fn rt_values(&self, f: RtFn, a: &X, b: &X) -> pi::Expr {
        self.nd(
            K::Rt {
                f,
                args: vec![Some(self.to_value(a)), Some(self.to_value(b))],
            },
            &T::Value,
        )
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr) -> Option<X> {
        if op == BinOp::Coalesce {
            return self.coalesce(l, r);
        }
        if matches!(op, BinOp::And | BinOp::Or) {
            let a = self.expr(l)?;
            let b = self.expr(r)?;
            let (a, b) = (self.truthy(&a), self.truthy(&b));
            let op = if op == BinOp::And {
                pi::LogicOp::And
            } else {
                pi::LogicOp::Or
            };
            return Some(self.mk(
                K::Logic {
                    op,
                    a: Box::new(a),
                    b: Box::new(b),
                },
                T::Bool,
            ));
        }
        if op == BinOp::Instanceof {
            let a = self.expr(l)?;
            let (Expr::ClassName(c) | Expr::Const(c)) = r else {
                return self.not_yet("dynamic instanceof", "");
            };
            let (ty, nullable) = match &a.ty {
                T::Opt(inner) => (&**inner, true),
                ty => (ty, false),
            };
            if let T::Obj(got) = ty {
                let mut yes = self.world.is_instance_of(got, c);
                if !yes && self.world.class(c).is_none() {
                    return self.not_yet("instanceof a class that isn't a service", c.clone());
                }
                if !yes && self.world.is_interface(got) {
                    // An interface-typed operand can stand for more than one
                    // concrete class. Only fold a result shared by every arm.
                    if !self.world.covers_interface(got) {
                        return self.not_yet("instanceof on an incomplete interface", got.clone());
                    }
                    let arms = self.world.implementors(got);
                    let hits = arms
                        .iter()
                        .filter(|k| self.world.is_instance_of(&k.fqn, c))
                        .count();
                    if hits != 0 && hits != arms.len() {
                        return self.not_yet("instanceof depends on the concrete class", c.clone());
                    }
                    yes = hits != 0;
                }
                if nullable && yes {
                    let absent = self.nd(K::IsNone(bx(&a)), &T::Bool);
                    return Some(xn(self.not_if(true, absent), T::Bool));
                }
                if matches!(l, Expr::Var(_)) {
                    return Some(self.mk(K::Bool(yes), T::Bool));
                }
                if nullable {
                    // Keep the side effects of the nullable expression.
                    return Some(self.mk(
                        K::Logic {
                            op: pi::LogicOp::And,
                            a: Box::new(self.nd(K::IsNone(bx(&a)), &T::Bool)),
                            b: Box::new(self.nd(K::Bool(false), &T::Bool)),
                        },
                        T::Bool,
                    ));
                }
                // Calls and constructors must still run exactly once. A typed
                // object is never null, even when the class test is false.
                let absent = self.nd(K::ValueIsNull(Box::new(self.to_value(&a))), &T::Bool);
                return Some(xn(self.not_if(yes, absent), T::Bool));
            }
            let Some(k) = self.world.class(c) else {
                return self.not_yet("instanceof a class that isn't a service", c.clone());
            };
            // IsInstance in both targets tests a single concrete type.
            if self.world.is_interface(c) || self.world.is_extended(c) {
                return self.not_yet("untyped instanceof a parent class or interface", c.clone());
            }
            return Some(self.mk(
                K::IsInstance {
                    value: Box::new(self.to_value(&a)),
                    class: self.world.cref(&k.fqn),
                },
                T::Bool,
            ));
        }
        let a = self.expr(l)?;
        let b = self.expr(r)?;
        let num = |t: &T| matches!(t, T::Int | T::Float);
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let (int_f, value_f, arith) = match op {
                    BinOp::Add => (RtFn::IntAdd, RtFn::Add, pi::ArithOp::Add),
                    BinOp::Sub => (RtFn::IntSub, RtFn::Sub, pi::ArithOp::Sub),
                    _ => (RtFn::IntMul, RtFn::Mul, pi::ArithOp::Mul),
                };
                Some(match (&a.ty, &b.ty) {
                    (T::Int, T::Int) => self.mk(
                        K::Rt {
                            f: int_f,
                            args: vec![Some(a.node.clone()), Some(b.node.clone())],
                        },
                        T::Int,
                    ),
                    (ta, tb) if num(ta) && num(tb) => self.mk(
                        K::FloatArith {
                            op: arith,
                            a: Box::new(self.as_f64(&a)),
                            b: Box::new(self.as_f64(&b)),
                        },
                        T::Float,
                    ),
                    // A float with any other operand is a float in PHP (or the operator's
                    // `TypeError`, which `php_rt` throws): v0.12.
                    (T::Float, _) | (_, T::Float) => {
                        let call = self.rt_values(value_f, &a, &b);
                        self.mk(
                            K::FromValue {
                                x: Box::new(call),
                                strict: true,
                            },
                            T::Float,
                        )
                    }
                    _ => xn(self.rt_values(value_f, &a, &b), T::Value),
                })
            }
            BinOp::Div => Some(match (&a.ty, &b.ty) {
                (T::Int, T::Int) => {
                    let av = self.nd(K::IntValue(bx(&a)), &T::Value);
                    let bv = self.nd(K::IntValue(bx(&b)), &T::Value);
                    self.mk(
                        K::Rt {
                            f: RtFn::Div,
                            args: vec![Some(av), Some(bv)],
                        },
                        T::Value,
                    )
                }
                (ta, tb) if num(ta) && num(tb) => self.mk(
                    K::Rt {
                        f: RtFn::Fdiv,
                        args: vec![Some(self.as_f64(&a)), Some(self.as_f64(&b))],
                    },
                    T::Float,
                ),
                (T::Float, _) | (_, T::Float) => {
                    let call = self.rt_values(RtFn::Div, &a, &b);
                    self.mk(
                        K::FromValue {
                            x: Box::new(call),
                            strict: true,
                        },
                        T::Float,
                    )
                }
                _ => xn(self.rt_values(RtFn::Div, &a, &b), T::Value),
            }),
            BinOp::Mod => Some(match (&a.ty, &b.ty) {
                (T::Int, T::Int) => self.mk(
                    K::Rt {
                        f: RtFn::IntMod,
                        args: vec![Some(a.node.clone()), Some(b.node.clone())],
                    },
                    T::Int,
                ),
                _ => {
                    let modulo = self.rt_values(RtFn::Modulo, &a, &b);
                    self.mk(
                        K::Rt {
                            f: RtFn::ToInt,
                            args: vec![Some(modulo)],
                        },
                        T::Int,
                    )
                }
            }),
            BinOp::Pow => Some(xn(self.rt_values(RtFn::Pow, &a, &b), T::Value)),
            BinOp::Concat => {
                let (x, y) = (self.string_of(&a)?, self.string_of(&b)?);
                Some(self.mk(
                    K::Rt {
                        f: RtFn::Concat,
                        args: vec![Some(x), Some(y)],
                    },
                    T::Str,
                ))
            }
            BinOp::Identical | BinOp::NotIdentical => {
                let neg = op == BinOp::NotIdentical;
                let same = matches!(
                    (&a.ty, &b.ty),
                    (T::Int, T::Int) | (T::Str, T::Str) | (T::Bool, T::Bool) | (T::Float, T::Float)
                ) || matches!((&a.ty, &b.ty), (T::Obj(x), T::Obj(y)) if x == y && self.world.is_enum(x));
                if same {
                    // `$this` in an enum's method is `&Self`: compared as the case it is.
                    let e = self.cmp_eq(a.node.clone(), b.node.clone());
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                // An optional enum and a case (`$e === E::A` after `tryFrom()`, v0.12).
                let opt_enum = |o: &T, c: &T| matches!((o, c), (T::Opt(i), T::Obj(y)) if **i == T::Obj(y.clone()) && self.world.is_enum(y));
                if opt_enum(&a.ty, &b.ty) {
                    let some = self.nd(K::SomeOf(bx(&b)), &a.ty);
                    let e = self.cmp_eq(a.node.clone(), some);
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                if opt_enum(&b.ty, &a.ty) {
                    let some = self.nd(K::SomeOf(bx(&a)), &b.ty);
                    let e = self.cmp_eq(some, b.node.clone());
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                if matches!(b.ty, T::Null)
                    && let T::Opt(_) = a.ty
                {
                    let e = self.nd(K::IsNone(self.null_operand(&a)), &T::Bool);
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                if matches!(a.ty, T::Null)
                    && let T::Opt(_) = b.ty
                {
                    let e = self.nd(K::IsNone(self.null_operand(&b)), &T::Bool);
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                let e = self.nd(
                    K::Rt {
                        f: RtFn::Identical,
                        args: vec![Some(self.to_value(&a)), Some(self.to_value(&b))],
                    },
                    &T::Bool,
                );
                Some(xn(self.not_if(neg, e), T::Bool))
            }
            BinOp::Eq | BinOp::NotEq => {
                let neg = op == BinOp::NotEq;
                // Two cases of one enum: PHP's `==` is identity for enums (v0.12).
                if matches!((&a.ty, &b.ty), (T::Obj(x), T::Obj(y)) if x == y && self.world.is_enum(x))
                {
                    let e = self.cmp_eq(a.node.clone(), b.node.clone());
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                if num(&a.ty) && num(&b.ty) {
                    let (x, y) = if a.ty == b.ty {
                        (a.node.clone(), b.node.clone())
                    } else {
                        (self.as_f64(&a), self.as_f64(&b))
                    };
                    let e = self.cmp_eq(x, y);
                    return Some(xn(self.not_if(neg, e), T::Bool));
                }
                let e = self.nd(
                    K::Rt {
                        f: RtFn::LooseEq,
                        args: vec![Some(self.to_value(&a)), Some(self.to_value(&b))],
                    },
                    &T::Bool,
                );
                Some(xn(self.not_if(neg, e), T::Bool))
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let (cmp, f) = match op {
                    BinOp::Lt => (pi::CmpOp::Lt, RtFn::Lt),
                    BinOp::Le => (pi::CmpOp::Le, RtFn::Le),
                    BinOp::Gt => (pi::CmpOp::Gt, RtFn::Gt),
                    _ => (pi::CmpOp::Ge, RtFn::Ge),
                };
                if num(&a.ty) && num(&b.ty) {
                    let (x, y) = if a.ty == b.ty {
                        (a.node.clone(), b.node.clone())
                    } else {
                        (self.as_f64(&a), self.as_f64(&b))
                    };
                    return Some(self.mk(
                        K::Cmp {
                            op: cmp,
                            a: Box::new(x),
                            b: Box::new(y),
                        },
                        T::Bool,
                    ));
                }
                Some(self.mk(
                    K::Rt {
                        f,
                        args: vec![Some(self.to_value(&a)), Some(self.to_value(&b))],
                    },
                    T::Bool,
                ))
            }
            BinOp::Spaceship => {
                let compare = self.nd(
                    K::Rt {
                        f: RtFn::Compare,
                        args: vec![Some(self.to_value(&a)), Some(self.to_value(&b))],
                    },
                    &T::Int,
                );
                Some(self.mk(K::IntFrom(Box::new(compare)), T::Int))
            }
            BinOp::Xor => {
                let (x, y) = (self.truthy(&a), self.truthy(&b));
                Some(self.mk(
                    K::Logic {
                        op: pi::LogicOp::Xor,
                        a: Box::new(x),
                        b: Box::new(y),
                    },
                    T::Bool,
                ))
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                if !(a.ty == T::Int && b.ty == T::Int) {
                    if self.typing {
                        return Some(self.mk(K::Hole, T::Int));
                    }
                    return self.not_yet("bitwise operator on a non-integer", "");
                }
                let bit = |op: pi::BitOp| K::Bit {
                    op,
                    a: bx(&a),
                    b: bx(&b),
                };
                let shift = |f: RtFn| K::Rt {
                    f,
                    args: vec![Some(a.node.clone()), Some(b.node.clone())],
                };
                Some(match op {
                    BinOp::BitAnd => self.mk(bit(pi::BitOp::And), T::Int),
                    BinOp::BitOr => self.mk(bit(pi::BitOp::Or), T::Int),
                    BinOp::BitXor => self.mk(bit(pi::BitOp::Xor), T::Int),
                    BinOp::Shl => self.mk(shift(RtFn::Shl), T::Int),
                    _ => self.mk(shift(RtFn::Shr), T::Int),
                })
            }
            _ => self.not_yet("operator", format!("{op:?}")),
        }
    }

    fn coalesce(&mut self, l: &Expr, r: &Expr) -> Option<X> {
        // A typed left side that can't be null is the value itself.
        let lx_ty = match l {
            Expr::Var(_) | Expr::Prop { .. } => self.expr(l).map(|x| x.ty),
            _ => None,
        };
        if let Some(t) = &lx_ty
            && matches!(t, T::Int | T::Float | T::Str | T::Bool | T::Obj(_))
        {
            return self.expr(l);
        }
        let opt = self.opt_read(l)?;
        let b = self.expr(r)?;
        // A `match`, not `unwrap_or_else(|| ..)`: the default may use `?`, and it runs only when
        // the left side is null, as PHP's `??` does.
        let default = if b.ty == T::Never {
            b.node
        } else {
            self.to_value_owned(&b)
        };
        Some(self.mk(
            K::Coalesce {
                left: Box::new(opt),
                default: Box::new(default),
            },
            T::Value,
        ))
    }

    /// A closure argument (`fn (T $x): R => ...`) as a callback over untyped values.
    fn closure(&mut self, e: &Expr, returns_bool: bool) -> Option<pi::Expr> {
        // A built-in function named as a callable (`array_map('intval', $xs)`): PHP calls it with
        // the one value, as the arrow function `fn ($v) => intval($v)` does.
        if let Expr::Str(name) = e
            && matches!(
                name.to_ascii_lowercase().as_str(),
                "intval"
                    | "floatval"
                    | "strval"
                    | "boolval"
                    | "trim"
                    | "strtolower"
                    | "strtoupper"
                    | "ucfirst"
                    | "abs"
            )
        {
            let v = "cognate_value".to_owned();
            let f = FunctionLike {
                name: String::new(),
                line: self.line,
                end_line: self.line,
                params: vec![php::Param {
                    name: v.clone(),
                    hint: None,
                    union: false,
                    nullable: false,
                    default: None,
                    variadic: false,
                    by_ref: false,
                    promoted: None,
                    readonly: false,
                    doc: None,
                    attributes: Vec::new(),
                }],
                returns: None,
                body: vec![Stmt::Return(
                    self.line,
                    Some(match name.to_ascii_lowercase().as_str() {
                        // `intval($v)` is `(int) $v` (base 10), and so on.
                        "intval" => Expr::Unary(UnOp::CastInt, Box::new(Expr::Var(v))),
                        "floatval" => Expr::Unary(UnOp::CastFloat, Box::new(Expr::Var(v))),
                        "strval" => Expr::Unary(UnOp::CastString, Box::new(Expr::Var(v))),
                        "boolval" => Expr::Unary(UnOp::CastBool, Box::new(Expr::Var(v))),
                        f => Expr::Call(
                            f.to_owned(),
                            vec![php::Arg {
                                name: None,
                                value: Expr::Var(v),
                                spread: false,
                            }],
                        ),
                    }),
                )],
                is_static: true,
                visibility: Visibility::Public,
                uses: Vec::new(),
                arrow: true,
                doc: None,
                is_abstract: false,
                attributes: Vec::new(),
            };
            return self.closure(&Expr::Closure(Box::new(f)), returns_bool);
        }
        let Expr::Closure(f) = e else {
            return self.not_yet("callback that isn't a closure", format!("{e:?}"));
        };
        if !f.uses.is_empty() && !f.arrow {
            // An object captured by value still shares its handle. The
            // callback runs immediately. Saving it or rebinding the variable
            // inside an expression is outside the translated subset.
            for u in &f.uses {
                if !self.vars.contains_key(u) {
                    return self.not_yet("closure use of an unknown variable", u.clone());
                }
            }
        }
        if f.params.len() != 1 {
            return self.not_yet("callback with other than one parameter", "");
        }
        let p = &f.params[0];
        let known: BTreeSet<String> = self.world.classes.keys().cloned().collect();
        let pty = match hint_type(p.hint.as_deref(), p.nullable, &known) {
            Ok(t) => t,
            Err(h) => return self.not_yet("callback parameter type", h),
        };
        self.check_object_input(&pty)?;
        let [Stmt::Return(_, Some(body))] = f.body.as_slice() else {
            return self.not_yet("callback with a statement body", "");
        };
        let object = match &pty {
            T::Opt(inner) => &**inner,
            ty => ty,
        };
        if let T::Obj(c) = object
            && self.world.mutable(c)
        {
            return self.not_yet("mutable object callback parameter", c.clone());
        }
        let saved = self.vars.clone();
        self.vars.insert(p.name.clone(), pty.clone());
        let was_declared = self.declared.insert(p.name.clone());
        self.closure_depth += 1;
        let x = self.expr(body);
        self.closure_depth -= 1;
        if was_declared {
            self.declared.remove(&p.name);
        }
        let x = x?;
        let ret_hint = f.returns.as_deref().map(|h| {
            let name = h.trim_start_matches('?');
            hint_type(Some(name), h.starts_with('?'), &known)
        });
        if x.ty == T::Value {
            match &ret_hint {
                Some(Ok(ty)) => self.check_object_input(ty)?,
                Some(Err(h)) if self.world.is_extended(h) => {
                    return self.not_yet("callback return of an external parent type", h.clone());
                }
                _ => {}
            }
        }
        let body = if returns_bool {
            self.truthy(&x)
        } else {
            match ret_hint {
                Some(Ok(rt)) if rt != T::Value && rt != x.ty => {
                    let mut c = self.convert(x, &rt)?;
                    // A value of the declared return type, whatever the body's (a `throw`).
                    c.ty = self.world.ir_ty(&rt);
                    self.nd(
                        K::ToValue {
                            x: Box::new(c),
                            read_only: false,
                        },
                        &T::Value,
                    )
                }
                _ => self.to_value_owned(&x),
            }
        };
        self.vars = saved;
        Some(self.nd(
            K::Closure(Box::new(pi::Closure {
                param: p.name.clone(),
                param_ty: self.world.ir_ty(&pty),
                strict: self.class.strict,
                body,
            })),
            &T::Value,
        ))
    }

    /// Laravel's `Arr::except($array, $keys)` with literal keys: `Arr::forget` on a copy, which for
    /// a key without a `.` unsets it at the top level (Laravel 13 `Arr::forget`); a dotted key
    /// walks into the array and isn't translated yet.
    fn arr_except(&mut self, args: &[php::Arg]) -> Option<X> {
        if args.len() != 2 || args.iter().any(|a| a.spread || a.name.is_some()) {
            return self.not_yet("Arr::except() of another shape", String::new());
        }
        let keys: Vec<String> = match &args[1].value {
            Expr::Str(k) => vec![k.clone()],
            Expr::Array(items) => {
                let mut out = Vec::new();
                for i in items {
                    match (&i.key, &i.value) {
                        (None, Expr::Str(k)) => out.push(k.clone()),
                        _ => {
                            return self.not_yet("Arr::except() with computed keys", String::new());
                        }
                    }
                }
                out
            }
            _ => return self.not_yet("Arr::except() with computed keys", String::new()),
        };
        if keys.iter().any(|k| k.contains('.')) {
            return self.not_yet("Arr::except() with a dotted key", keys.join(", "));
        }
        let arr = self.expr(&args[0].value)?;
        let array = self.to_value_owned(&arr);
        Some(self.mk(
            K::ArrExcept {
                array: Box::new(array),
                keys,
            },
            T::Value,
        ))
    }

    fn call(&mut self, name: &str, args: &[php::Arg]) -> Option<X> {
        if args.iter().any(|a| a.spread || a.name.is_some()) {
            return self.not_yet(
                "named or spread arguments to a PHP function",
                name.to_owned(),
            );
        }
        if let Some(why) = crate::php_args::refused(args) {
            return self.not_yet(why, String::new());
        }
        // A function's parameters are listed before it is translated.
        if !crate::php_args::listed(name) {
            return self.unknown_function(name);
        }
        let arg = |i: usize| args.get(i).map(|a| &a.value);
        let w = self.world;
        macro_rules! a {
            ($i:expr, $t:expr) => {{
                let e = arg($i)?;
                self.expr_as(e, &$t)?
            }};
        }
        macro_rules! v {
            ($i:expr) => {{
                let e = arg($i)?;
                let x = self.expr(e)?;
                self.to_value(&x)
            }};
        }
        macro_rules! opt {
            ($i:expr, $t:expr, $d:expr) => {{
                match arg($i) {
                    Some(e) => self.expr_as(e, &$t)?,
                    None => $d,
                }
            }};
        }
        // A runtime function of these arguments, of type `ty`.
        let rt = |f: RtFn, xs: Vec<pi::Expr>, ty: T| {
            Some(xk(
                w,
                K::Rt {
                    f,
                    args: xs.into_iter().map(Some).collect(),
                },
                ty,
            ))
        };
        // A literal the PHP function's default is.
        let lit = |kind: K, ty: T| nk(w, kind, &ty);
        let n = args.len();
        match name {
            "strlen" => rt(RtFn::Strlen, vec![a!(0, T::Str)], T::Int),
            "substr" => {
                let len = match arg(2) {
                    Some(e) => Some(self.expr_as(e, &T::Int)?),
                    None => None,
                };
                let s = a!(0, T::Str);
                let start = a!(1, T::Int);
                Some(xk(
                    w,
                    K::Rt {
                        f: RtFn::Substr,
                        args: vec![Some(s), Some(start), len],
                    },
                    T::Str,
                ))
            }
            "strtoupper" | "strtolower" | "ucfirst" | "bin2hex" | "base64_encode" => {
                let f = match name {
                    "strtoupper" => RtFn::Strtoupper,
                    "strtolower" => RtFn::Strtolower,
                    "ucfirst" => RtFn::Ucfirst,
                    "bin2hex" => RtFn::Bin2hex,
                    _ => RtFn::Base64Encode,
                };
                rt(f, vec![a!(0, T::Str)], T::Str)
            }
            // PHP's warning about a bad `..` range names `chop()`, the runtime's `rtrim()`.
            "chop"
                if arg(1).is_some_and(
                    |list| !matches!(list, Expr::Str(list) if !list.contains("..")),
                ) =>
            {
                self.not_yet(
                    "chop() with a list that isn't a text without `..`",
                    String::new(),
                )
            }
            "trim" | "rtrim" | "ltrim" | "chop" => {
                let f = match name {
                    "trim" => RtFn::Trim,
                    "ltrim" => RtFn::Ltrim,
                    _ => RtFn::Rtrim,
                };
                let chars = match arg(1) {
                    Some(e) => Some(self.expr_as(e, &T::Str)?),
                    None => None,
                };
                let s = a!(0, T::Str);
                Some(xk(
                    w,
                    K::Rt {
                        f,
                        args: vec![Some(s), chars],
                    },
                    T::Str,
                ))
            }
            "strtr" if n == 3 => rt(
                RtFn::Strtr,
                vec![a!(0, T::Str), a!(1, T::Str), a!(2, T::Str)],
                T::Str,
            ),
            "str_replace" if n == 3 => rt(
                RtFn::StrReplace,
                vec![a!(0, T::Str), a!(1, T::Str), a!(2, T::Str)],
                T::Str,
            ),
            "str_contains" | "str_starts_with" | "str_ends_with" => {
                let f = match name {
                    "str_contains" => RtFn::StrContains,
                    "str_starts_with" => RtFn::StrStartsWith,
                    _ => RtFn::StrEndsWith,
                };
                rt(f, vec![a!(0, T::Str), a!(1, T::Str)], T::Bool)
            }
            "str_pad" => {
                let pad = opt!(2, T::Str, lit(K::Str(" ".to_owned()), T::Str));
                let kind = opt!(3, T::Int, lit(K::Int(1), T::Int));
                let s = a!(0, T::Str);
                let len = a!(1, T::Int);
                rt(RtFn::StrPad, vec![s, len, pad, kind], T::Str)
            }
            "str_repeat" => rt(RtFn::StrRepeat, vec![a!(0, T::Str), a!(1, T::Int)], T::Str),
            "implode" | "join" if n == 2 => rt(RtFn::Implode, vec![a!(0, T::Str), v!(1)], T::Str),
            "explode" => {
                let limit = match arg(2) {
                    Some(e) => Some(self.expr_as(e, &T::Int)?),
                    None => None,
                };
                let d = a!(0, T::Str);
                let s = a!(1, T::Str);
                Some(xk(
                    w,
                    K::Rt {
                        f: RtFn::Explode,
                        args: vec![Some(d), Some(s), limit],
                    },
                    T::Value,
                ))
            }
            "sprintf" if n >= 1 => {
                let mut vs = vec![a!(0, T::Str)];
                for i in 1..n {
                    let e = arg(i)?;
                    let xx = self.expr(e)?;
                    vs.push(self.to_value_owned(&xx));
                }
                rt(RtFn::Sprintf, vs, T::Str)
            }
            "number_format" => {
                if let Some(why) = &w.rounding_gap {
                    return self.not_yet("number_format()", why.clone());
                }
                // `int|float $num`: an int takes PHP's integer path (exact, `_long`).
                let num = self.expr(arg(0)?)?;
                let dec = opt!(1, T::Int, lit(K::Int(0), T::Int));
                let dp = opt!(2, T::Str, lit(K::Str(".".to_owned()), T::Str));
                let ts = opt!(3, T::Str, lit(K::Str(",".to_owned()), T::Str));
                match num.ty {
                    T::Int => rt(RtFn::NumberFormatLong, vec![num.node, dec, dp, ts], T::Str),
                    T::Float => rt(RtFn::NumberFormat, vec![num.node, dec, dp, ts], T::Str),
                    _ => {
                        let v = self.to_value(&num);
                        rt(RtFn::NumberFormatValue, vec![v, dec, dp, ts], T::Str)
                    }
                }
            }
            "hexdec" => rt(RtFn::Hexdec, vec![a!(0, T::Str)], T::Value),
            "dechex" => rt(RtFn::Dechex, vec![a!(0, T::Int)], T::Str),
            "base64_decode" => {
                let strict = opt!(1, T::Bool, lit(K::Bool(false), T::Bool));
                rt(RtFn::Base64Decode, vec![a!(0, T::Str), strict], T::Value)
            }
            "hash" => {
                let bin = opt!(2, T::Bool, lit(K::Bool(false), T::Bool));
                rt(RtFn::Hash, vec![a!(0, T::Str), a!(1, T::Str), bin], T::Str)
            }
            "hash_hmac" => {
                let bin = opt!(3, T::Bool, lit(K::Bool(false), T::Bool));
                rt(
                    RtFn::HashHmac,
                    vec![a!(0, T::Str), a!(1, T::Str), a!(2, T::Str), bin],
                    T::Str,
                )
            }
            "hash_equals" => rt(
                RtFn::HashEquals,
                vec![a!(0, T::Str), a!(1, T::Str)],
                T::Bool,
            ),
            "json_encode" => {
                let flags = opt!(1, T::Int, lit(K::Int(0), T::Int));
                rt(RtFn::JsonEncode, vec![v!(0), flags], T::Value)
            }
            "json_decode" => {
                if !matches!(arg(1), Some(Expr::Bool(true))) {
                    return self.not_yet("json_decode to objects (stdClass)", "");
                }
                rt(RtFn::JsonDecodeAssoc, vec![a!(0, T::Str)], T::Value)
            }
            "count" | "sizeof" => rt(RtFn::Count, vec![v!(0)], T::Int),
            // One key (v0.12); `array_rand($a, $n)` returns an array of keys.
            "array_rand" if n == 1 => rt(RtFn::ArrayRand, vec![v!(0)], T::Value),
            // The one-argument runtime operation returns every key. Discarding
            // a filter would also discard its evaluation and its strictness.
            "array_keys" if n > 1 => self.not_yet("array_keys() with a filter", ""),
            "array_values" | "array_keys" | "array_sum" | "array_flip" => {
                let f = match name {
                    "array_values" => RtFn::ArrayValues,
                    "array_keys" => RtFn::ArrayKeys,
                    "array_sum" => RtFn::ArraySum,
                    _ => RtFn::ArrayFlip,
                };
                rt(f, vec![v!(0)], T::Value)
            }
            "array_diff_key" | "array_merge" => {
                let mut vs = Vec::new();
                for i in 0..n {
                    let e = arg(i)?;
                    let xx = self.expr(e)?;
                    vs.push(self.to_value_owned(&xx));
                }
                let f = if name == "array_merge" {
                    RtFn::ArrayMerge
                } else {
                    RtFn::ArrayDiffKey
                };
                rt(f, vs, T::Value)
            }
            "array_fill" => rt(
                RtFn::ArrayFill,
                vec![a!(0, T::Int), a!(1, T::Int), v!(2)],
                T::Value,
            ),
            "in_array" => {
                let strict = opt!(2, T::Bool, lit(K::Bool(false), T::Bool));
                let value = self.expr(arg(0)?)?;
                let text = |e: &Expr| match e {
                    Expr::Var(v) => self.vars.get(v).is_none_or(may_be_text),
                    _ => true,
                };
                let numbers = || self.writes_numbers();
                if !matches!(arg(2), Some(Expr::Bool(true)))
                    && may_be_text(&value.ty)
                    && crate::written_list::depends_on_opcache(arg(1)?, text, numbers)
                {
                    return self.not_yet(crate::written_list::GAP, crate::written_list::EVIDENCE);
                }
                let value = self.to_value(&value);
                rt(RtFn::InArray, vec![value, v!(1), strict], T::Bool)
            }
            "array_key_exists" => rt(RtFn::ArrayKeyExists, vec![v!(0), v!(1)], T::Bool),
            "array_is_list" => rt(RtFn::ArrayIsList, vec![v!(0)], T::Bool),
            "array_map" if n == 2 => {
                let f = self.closure(arg(0)?, false)?;
                rt(RtFn::ArrayMap, vec![v!(1), f], T::Value)
            }
            "array_filter" if n == 1 => rt(RtFn::ArrayFilterTruthy, vec![v!(0)], T::Value),
            "array_filter" if n == 2 => {
                let f = self.closure(arg(1)?, true)?;
                rt(RtFn::ArrayFilter, vec![v!(0), f], T::Value)
            }
            "is_array" | "is_int" | "is_string" | "is_numeric" => {
                let f = match name {
                    "is_array" => RtFn::IsArray,
                    "is_int" => RtFn::IsInt,
                    "is_string" => RtFn::IsString,
                    _ => RtFn::IsNumeric,
                };
                rt(f, vec![v!(0)], T::Bool)
            }
            "is_null" => {
                let v = v!(0);
                Some(xk(w, K::ValueIsNull(Box::new(v)), T::Bool))
            }
            "min" | "max" => {
                let mut vs = Vec::new();
                let mut floats = n > 0;
                for i in 0..n {
                    let e = arg(i)?;
                    let xx = self.expr(e)?;
                    floats &= xx.ty == T::Float;
                    vs.push(self.to_value_owned(&xx));
                }
                let f = if name == "min" { RtFn::Min } else { RtFn::Max };
                // Over floats only, PHP's `min()`/`max()` gives one of them (v0.12).
                if floats && n > 1 {
                    let call = nk(
                        w,
                        K::Rt {
                            f,
                            args: vs.into_iter().map(Some).collect(),
                        },
                        &T::Value,
                    );
                    return Some(xk(
                        w,
                        K::FromValue {
                            x: Box::new(call),
                            strict: true,
                        },
                        T::Float,
                    ));
                }
                rt(f, vs, T::Value)
            }
            "round" => {
                if n > 2 {
                    return self.not_yet("round() with a mode", "");
                }
                if let Some(why) = &w.rounding_gap {
                    return self.not_yet("round()", why.clone());
                }
                let places = opt!(1, T::Int, lit(K::Int(0), T::Int));
                let e = arg(0)?;
                let v = self.expr(e)?;
                match v.ty {
                    // An int with places is itself: PHP 8.4 moves some floats of the same value
                    // (`round(897296494307695.0, 1)` is 897296494307695.1).
                    T::Float => rt(RtFn::Round, vec![v.node, places], T::Float),
                    _ => {
                        let call = nk(
                            w,
                            K::Rt {
                                f: RtFn::RoundValue,
                                args: vec![Some(self.to_value(&v)), Some(places)],
                            },
                            &T::Value,
                        );
                        Some(xk(
                            w,
                            K::FromValue {
                                x: Box::new(call),
                                strict: true,
                            },
                            T::Float,
                        ))
                    }
                }
            }
            "floor" | "ceil" => {
                let e = arg(0)?;
                let v = self.expr(e)?;
                let f = if name == "floor" {
                    pi::FloatFn::Floor
                } else {
                    pi::FloatFn::Ceil
                };
                match v.ty {
                    T::Float | T::Int => Some(xk(
                        w,
                        K::FloatMath {
                            f,
                            x: Box::new(self.as_f64(&v)),
                        },
                        T::Float,
                    )),
                    _ => self.not_yet("floor/ceil of an untyped value", ""),
                }
            }
            "abs" => {
                let e = arg(0)?;
                let v = self.expr(e)?;
                match v.ty {
                    T::Float => Some(xk(
                        w,
                        K::FloatMath {
                            f: pi::FloatFn::Abs,
                            x: bx(&v),
                        },
                        T::Float,
                    )),
                    _ => rt(RtFn::Abs, vec![self.to_value(&v)], T::Value),
                }
            }
            "intdiv" => rt(RtFn::Intdiv, vec![a!(0, T::Int), a!(1, T::Int)], T::Int),
            "mt_srand" => {
                let mode = opt!(
                    1,
                    T::Int,
                    lit(K::Const(pi::PhpConst::MtRandMt19937), T::Int)
                );
                rt(RtFn::MtSrand, vec![a!(0, T::Int), mode], T::Void)
            }
            "mt_rand" if n == 0 => rt(RtFn::MtRand, Vec::new(), T::Int),
            "mt_rand" if n == 2 => rt(
                RtFn::MtRandRange,
                vec![a!(0, T::Int), a!(1, T::Int)],
                T::Int,
            ),
            "mt_getrandmax" => rt(RtFn::MtGetrandmax, Vec::new(), T::Int),
            "random_int" => rt(RtFn::RandomInt, vec![a!(0, T::Int), a!(1, T::Int)], T::Int),
            "random_bytes" => rt(RtFn::RandomBytes, vec![a!(0, T::Int)], T::Str),
            "time" => rt(RtFn::Time, Vec::new(), T::Int),
            "config" => {
                if n == 0 {
                    return self.not_yet("config() without a key", "");
                }
                let default = match arg(1) {
                    Some(e) => {
                        let xx = self.expr(e)?;
                        self.to_value_owned(&xx)
                    }
                    None => lit(K::Null, T::Null),
                };
                rt(RtFn::Config, vec![a!(0, T::Str), default], T::Value)
            }
            other => self.unknown_function(other),
        }
    }

    fn unknown_function(&mut self, name: &str) -> Option<X> {
        let (class, construct) = if matches!(
            name,
            "app"
                | "resolve"
                | "event"
                | "dispatch"
                | "cache"
                | "session"
                | "request"
                | "auth"
                | "logger"
                | "info"
                | "report"
                | "view"
                | "route"
                | "url"
                | "now"
                | "today"
                | "collect"
                | "data_get"
                | "trans"
                | "__"
        ) {
            (GapClass::NotYet, "Laravel helper in a service")
        } else if matches!(
            name,
            "call_user_func" | "call_user_func_array" | "func_get_args" | "compact" | "extract"
        ) {
            (GapClass::Dynamic, "dynamic PHP function")
        } else {
            (GapClass::NotYet, "PHP function")
        };
        let line = self.line;
        self.gap(line, class, construct, format!("`{name}()`"));
        None
    }
}

/// Settles `let` against `let mut` once a body is complete: a variable a later statement changes
/// is mutable. The walk enters every nested statement, also one inside an expression (`++$i`).
fn resolve_lets(s: &mut pi::Stmt, mutated: &BTreeSet<String>) {
    if let pi::Stmt::Let { var, mutable, .. } = s {
        *mutable = mutated.contains(var.as_str());
    }
    s.for_each_child_mut(&mut |st| resolve_lets(st, mutated), &mut |e| {
        resolve_lets_in(e, mutated)
    });
}

fn resolve_lets_in(e: &mut pi::Expr, mutated: &BTreeSet<String>) {
    e.for_each_child_mut(&mut |st| resolve_lets(st, mutated), &mut |x| {
        resolve_lets_in(x, mutated)
    });
}

/// Whether a closure inside `s` reads the variable `name`.
fn closure_uses(s: &Stmt, name: &str, used: &mut bool) {
    php::visit_stmt(s, &mut |e| {
        if let Expr::Closure(f) = e {
            for st in &f.body {
                php::visit_stmt(st, &mut |x| {
                    if matches!(x, Expr::Var(n) if n == name) {
                        *used = true;
                    }
                });
            }
        }
    });
}

/// The join of two assignment types: equal types stay, anything else is untyped.
fn join(a: &T, b: &T) -> T {
    if a == b {
        return a.clone();
    }
    match (a, b) {
        (T::Never, t) | (t, T::Never) => t.clone(),
        (T::Opt(x), y) | (y, T::Opt(x)) if **x == *y => T::Opt(x.clone()),
        (T::Null, T::Obj(c)) | (T::Obj(c), T::Null) => T::Opt(Box::new(T::Obj(c.clone()))),
        (T::Null, T::Opt(x)) | (T::Opt(x), T::Null) => T::Opt(x.clone()),
        _ => T::Value,
    }
}

/// Variables whose first assignment is a top-level statement (`true`) or nested (`false`).
fn first_assignments(stmts: &[Stmt]) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    for s in stmts {
        if let Stmt::Expr(
            _,
            Expr::Assign {
                op: AssignOp::Assign,
                target,
                ..
            },
        ) = s
            && let Expr::Var(n) = &**target
        {
            out.entry(n.clone()).or_insert(true);
        }
        php::visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, .. } = e {
                if let Expr::Var(n) = &**target {
                    out.entry(n.clone()).or_insert(false);
                }
                if let Expr::Array(items) = &**target {
                    for it in items {
                        if let Expr::Var(n) = &it.value {
                            out.entry(n.clone()).or_insert(false);
                        }
                    }
                }
            }
        });
        if let Stmt::Foreach { key, value, .. } = s {
            for e in [key.as_ref(), Some(value)].into_iter().flatten() {
                if let Expr::Var(n) = e {
                    out.entry(n.clone()).or_insert(false);
                }
            }
        }
    }
    out
}

/// Variables read before their first top-level assignment.
fn uses_before_assign(stmts: &[Stmt], assigned: &mut BTreeSet<String>, out: &mut BTreeSet<String>) {
    for s in stmts {
        let mut reads = BTreeSet::new();
        php::visit_stmt(s, &mut |e| {
            if let Expr::Var(n) = e {
                reads.insert(n.clone());
            }
        });
        let mut targets = BTreeSet::new();
        if let Stmt::Expr(
            _,
            Expr::Assign {
                op: AssignOp::Assign,
                target,
                value,
            },
        ) = s
            && let Expr::Var(n) = &**target
        {
            targets.insert(n.clone());
            let mut rhs = BTreeSet::new();
            php::visit_expr(value, &mut |e| {
                if let Expr::Var(m) = e {
                    rhs.insert(m.clone());
                }
            });
            reads = rhs;
        }
        for r in reads {
            if !assigned.contains(&r) && r != "this" {
                out.insert(r);
            }
        }
        // Foreach variables are bound by the loop.
        if let Stmt::Foreach { key, value, .. } = s {
            for e in [key.as_ref(), Some(value)].into_iter().flatten() {
                if let Expr::Var(n) = e {
                    out.remove(n);
                }
            }
        }
        assigned.extend(targets);
    }
}

fn occurs(s: &Stmt, name: &str) -> bool {
    let mut found = false;
    php::visit_stmt(s, &mut |e| {
        if matches!(e, Expr::Var(n) if n == name) {
            found = true;
        }
    });
    closure_uses(s, name, &mut found);
    found
}

fn expr_occurs(e: &Expr, name: &str) -> bool {
    let mut found = false;
    php::visit_expr(e, &mut |x| {
        if matches!(x, Expr::Var(n) if n == name) {
            found = true;
        }
    });
    found
}

/// Whether every use of `name` sits in one nested block whose first use is a plain assignment
/// at that block's top level: it can be declared there (`let`) instead of at the top.
fn block_local(stmts: &[Stmt], name: &str) -> bool {
    let uses: Vec<&Stmt> = stmts.iter().filter(|s| occurs(s, name)).collect();
    let Some(first) = uses.first() else {
        return false;
    };
    if let Stmt::Expr(
        _,
        Expr::Assign {
            op: AssignOp::Assign,
            target,
            value,
        },
    ) = first
        && matches!(&**target, Expr::Var(n) if n == name)
        && !expr_occurs(value, name)
    {
        return true;
    }
    if uses.len() != 1 {
        return false;
    }
    match first {
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            if branches.iter().any(|(c, _)| expr_occurs(c, name)) {
                return false;
            }
            let bodies: Vec<&Vec<Stmt>> = branches
                .iter()
                .map(|(_, b)| b)
                .chain(otherwise.iter())
                .filter(|b| b.iter().any(|s| occurs(s, name)))
                .collect();
            bodies.len() == 1 && block_local(bodies[0], name)
        }
        Stmt::While { cond, body, .. } => !expr_occurs(cond, name) && block_local(body, name),
        Stmt::Foreach {
            subject,
            key,
            value,
            body,
            ..
        } => {
            !expr_occurs(subject, name)
                && !key.as_ref().is_some_and(|k| expr_occurs(k, name))
                && !expr_occurs(value, name)
                && block_local(body, name)
        }
        _ => false,
    }
}

/// Whether evaluating `x` twice gives what evaluating it once gives, with no effect: a place
/// (a variable, a property) or a literal.
fn rereads_as_once(x: &X) -> bool {
    x.place
        || matches!(
            x.node.kind,
            K::Str(_)
                | K::Int(_)
                | K::Float(_)
                | K::Bool(_)
                | K::Null
                | K::RawInt(_)
                | K::Const(_)
                | K::EnumCase { .. }
                | K::ClassConst { .. }
        )
}

/// Whether control never falls off the end of these statements.
fn always_returns(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return(..)) => true,
        Some(Stmt::Expr(_, Expr::Throw(_))) => true,
        Some(Stmt::If {
            branches,
            otherwise: Some(o),
            ..
        }) => branches.iter().all(|(_, b)| always_returns(b)) && always_returns(o),
        _ => false,
    }
}

#[cfg(test)]
mod nested_borrow_tests {
    use super::*;

    #[test]
    fn a_scalar_argument_cannot_mutate_a_borrowed_receiver() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("app")).unwrap();
        std::fs::write(
            root.join("app/Counter.php"),
            r"<?php
            namespace App;
            final class Counter {
                private int $n = 0;
                public function bump(): int { $this->n++; return $this->n; }
                public function value(): int { return $this->n; }
                public function take(int $x): int { return $x; }
                public function add(int $x): int { $this->n += $x; return $this->n; }
                public static function step(Counter $c): int { return $c->bump(); }
                public function local(): int { $c = new Counter; return $c->bump(); }
                public function nestedLocal(): int {
                    $c = new Counter;
                    return $c->take($c->bump());
                }
                public function nested(): int { return $this->take($this->bump()); }
                public function nestedMut(): int { return $this->add($this->bump()); }
                public function nestedRef(): int { return $this->take(self::step($this)); }
                public function read(): int { return $this->take($this->value()); }
                public function other(Counter $c): int { return $this->take($c->bump()); }
            }
            final class Pair {
                public function __construct(public Counter $left, public Counter $right) {}
                public function same(): int { return $this->left->take($this->left->bump()); }
                public function apart(): int { return $this->left->take($this->right->bump()); }
            }
            ",
        )
        .unwrap();
        let file = root.join("php-facts.json");
        std::fs::write(
            &file,
            r#"{"schema":"cognate.php-facts/1","laravel":{"routes":[],"models":[]}}"#,
        )
        .unwrap();
        let facts = Facts::load(root, &file, None).unwrap();
        let output = analyze(&facts, &BTreeSet::new());
        let counter = &output.catalog.classes[r"App\Counter"].methods;
        for name in ["nested", "nestedlocal", "nestedmut", "nestedref"] {
            assert!(!counter[name].translated, "{name}");
        }
        for name in ["local", "read", "other", "take", "add", "step"] {
            assert!(counter[name].translated, "{name}");
        }
        let pair = &output.catalog.classes[r"App\Pair"].methods;
        assert!(!pair["same"].translated);
        assert!(pair["apart"].translated);
        for place in ["`$this`", "`$c`", "`$this->left`"] {
            let mut gaps = output.units.iter().flat_map(|u| &u.gaps);
            assert!(
                gaps.any(|g| {
                    g.construct == "nested mutation of a borrowed object" && g.evidence == place
                }),
                "{place}"
            );
        }
    }
}
