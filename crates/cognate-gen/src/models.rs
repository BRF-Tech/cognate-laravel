//! Models: `#[model]` structs from `model:show` (casts, hidden attributes, relations), the
//! live schema (column types) and the model's source (relation arguments, traits), plus Rust
//! enums for PHP backed-enum casts and morph enums for polymorphic relations.
//!
//! A column's cast is model:show's. A column model:show didn't list (a table it couldn't read)
//! takes the cast the model's own source proves (`cast_set`) where the generator models it
//! exactly (`exact_cast`), as if model:show had confirmed it; any other such column, and one
//! model:show lists without the cast the model's source declares, is left out with a gap naming
//! why (`column_cast`). A model that leaves out its key stays in PHP (`kept_without_key`), and so
//! does one that carries an attribute the generator doesn't read exactly (`kept_by_attributes`)
//! and one a global scope may reach (`global_scope`).

use std::collections::{BTreeMap, BTreeSet};

use crate::attributes::Site;
use crate::config::{self, ConnectionName};
use crate::facts::{Facts, PhpModel};
use crate::ir::{self, Driver, FieldType, RelationKind};
use crate::names;
use crate::php::{self, Expr};
use crate::relation_keys;
use crate::report::{Gap, GapClass, Kind, Status, Unit};
use crate::schema::{Column, DbSchema, Table};

/// What PHP does with a PostgreSQL `real` (float4) column that the generated model doesn't:
/// PDO reads it through float4's text, the shortest text that reads back as the same float4
/// (`extra_float_digits` 1), and PHP's float is that text's double, where a model field reads
/// the stored float4 itself. A write and a query value bind PHP's text, which the server reads
/// as a float4 there. Every such use answers 501 at generation ([`ir::Field::real4`]).
pub const REAL4_GAP: &str = "PHP reads real through PostgreSQL's float4 text";

/// A gap's evidence for a use of such a column, after its `table.column`.
pub const REAL4_WHY: &str = "PHP reads real through PostgreSQL's float4 text, and binds a float written to it or compared with it as text the server reads as a float4; the generated model reads and binds the float itself";

/// Names `#[model]` generates as associated functions or methods: a field can't use them.
const RESERVED: &[&str] = &[
    "query",
    "find",
    "find_or_fail",
    "create",
    "update",
    "delete",
    "all",
    "save",
    "fresh",
    "refresh",
    "load",
    "load_where",
    "with",
    "replicate",
    "increment",
    "decrement",
    "update_values",
    "first",
    "get",
    "key",
    "destroy",
    "is",
    "is_not",
    "exists",
];

pub struct Output {
    pub models: Vec<ir::Model>,
    /// Rust table descriptors available only to queries that never hydrate a row.
    pub(crate) query_only: Vec<ir::Model>,
    pub enums: Vec<ir::EnumType>,
    pub morphs: Vec<ir::MorphEnum>,
    pub units: Vec<Unit>,
    /// PHP class -> Rust struct, for the generated models.
    pub structs: BTreeMap<String, String>,
    /// PHP class -> why PHP keeps it, for a model whose key column the model leaves out
    /// (`kept_without_key`), that carries an attribute the generator doesn't read exactly
    /// (`kept_by_attributes`) or that a global scope may reach (`global_scope`): a gap on code
    /// that uses it, a generated model's relation to it included, names the reason.
    pub kept: BTreeMap<String, String>,
}

/// The gap of a column model:show didn't list whose cast, which only the model's own source
/// declares, the generator doesn't model exactly on the column's type (`cast_on`).
pub(crate) const UNCONFIRMED_CAST: &str =
    "cast model:show didn't confirm, not modelled on the column's type";
/// The gap of a column model:show lists without a cast while the model's own source declares one.
pub(crate) const LISTED_WITHOUT_CAST: &str =
    "column model:show lists without the cast its source declares";
/// The gap of a column model:show didn't list on a model whose cast set isn't provable
/// (`cast_set`).
pub(crate) const CAST_SET_NOT_PROVABLE: &str = "cast set not provable";
/// The gap of a column model:show didn't list on a model whose visibility isn't provable
/// (`visibility_set`).
pub(crate) const VISIBILITY_NOT_PROVABLE: &str = "visibility not provable";

/// The Laravel versions the generator supports: the range of every laravel/framework row of
/// `MODEL_CLASSES` (`supported`), as the shared table records it (`supported_laravel`). Two other
/// places define the same support: the Laravel legs of `.github/workflows/bridge.yml`'s matrix
/// (12 and 13) and docs/bridge.md's "Laravel 12 and 13" line. Change the three together.
pub const SUPPORTED_LARAVEL: &str = ">=12.0 <14";

/// A row of `MODEL_CLASSES`: class, package, range, role, cast, scope, and the class's direct
/// traits, comma-joined.
type ClassRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// The package classes a model's parents and traits reach, a copy of
/// php/tests/fixtures/model-classes.json (the medialibrary example's test checks each row against
/// the installed class; a generate.rs test checks this copy). `role`: `base` (a model may extend
/// it), `trait`, `parent`, `concern` and `machinery` (what a base uses), `runtime_scope`. `cast`:
/// `base`, `none`, `adds <column>: <cast>`, or `unknown`. `scope`: `free`, the scope class it
/// adds, `scoped-by` (applies the class's own `#[ScopedBy]`) or `deny-only`.
const MODEL_CLASSES: &[ClassRow] = &[
    (
        "Illuminate\\Database\\Eloquent\\Model",
        "laravel/framework",
        "supported",
        "base",
        "base",
        "free",
        "Illuminate\\Database\\Eloquent\\Concerns\\HasAttributes,Illuminate\\Database\\Eloquent\\Concerns\\HasEvents,Illuminate\\Database\\Eloquent\\Concerns\\HasGlobalScopes,Illuminate\\Database\\Eloquent\\Concerns\\HasRelationships,Illuminate\\Database\\Eloquent\\Concerns\\HasTimestamps,Illuminate\\Database\\Eloquent\\Concerns\\HasUniqueIds,Illuminate\\Database\\Eloquent\\Concerns\\HidesAttributes,Illuminate\\Database\\Eloquent\\Concerns\\GuardsAttributes,Illuminate\\Database\\Eloquent\\Concerns\\PreventsCircularRecursion,Illuminate\\Database\\Eloquent\\Concerns\\TransformsToResource,Illuminate\\Support\\Traits\\ForwardsCalls,Illuminate\\Database\\Eloquent\\HasCollection",
    ),
    (
        "Illuminate\\Foundation\\Auth\\User",
        "laravel/framework",
        "supported",
        "base",
        "base",
        "free",
        "Illuminate\\Auth\\Authenticatable,Illuminate\\Foundation\\Auth\\Access\\Authorizable,Illuminate\\Auth\\Passwords\\CanResetPassword,Illuminate\\Auth\\MustVerifyEmail",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Relations\\Pivot",
        "laravel/framework",
        "supported",
        "base",
        "base",
        "free",
        "Illuminate\\Database\\Eloquent\\Relations\\Concerns\\AsPivot",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HasAttributes",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HasEvents",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HasGlobalScopes",
        "laravel/framework",
        "supported",
        "machinery",
        "unknown",
        "scoped-by",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HasRelationships",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HasTimestamps",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HasUniqueIds",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\HidesAttributes",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\GuardsAttributes",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\PreventsCircularRecursion",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Concerns\\TransformsToResource",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Support\\Traits\\ForwardsCalls",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\HasCollection",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Relations\\Concerns\\AsPivot",
        "laravel/framework",
        "supported",
        "concern",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\SoftDeletes",
        "laravel/framework",
        "supported",
        "trait",
        "adds deleted_at: datetime",
        "Illuminate\\Database\\Eloquent\\SoftDeletingScope",
        "",
    ),
    (
        "Illuminate\\Database\\Eloquent\\Factories\\HasFactory",
        "laravel/framework",
        "supported",
        "trait",
        "none",
        "free",
        "",
    ),
    (
        "Illuminate\\Notifications\\Notifiable",
        "laravel/framework",
        "supported",
        "trait",
        "none",
        "free",
        "Illuminate\\Notifications\\HasDatabaseNotifications,Illuminate\\Notifications\\RoutesNotifications",
    ),
    (
        "Illuminate\\Notifications\\HasDatabaseNotifications",
        "laravel/framework",
        "supported",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Notifications\\RoutesNotifications",
        "laravel/framework",
        "supported",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Auth\\Authenticatable",
        "laravel/framework",
        "supported",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Foundation\\Auth\\Access\\Authorizable",
        "laravel/framework",
        "supported",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Auth\\Passwords\\CanResetPassword",
        "laravel/framework",
        "supported",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Illuminate\\Auth\\MustVerifyEmail",
        "laravel/framework",
        "supported",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Laravel\\Sanctum\\HasApiTokens",
        "laravel/sanctum",
        ">=4.0.0 <=4.5.0",
        "trait",
        "none",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Models\\Tenant",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "parent",
        "unknown",
        "free",
        "Stancl\\Tenancy\\Database\\Concerns\\CentralConnection,Stancl\\Tenancy\\Database\\Concerns\\GeneratesIds,Stancl\\Tenancy\\Database\\Concerns\\HasDataColumn,Stancl\\Tenancy\\Database\\Concerns\\HasInternalKeys,Stancl\\Tenancy\\Database\\Concerns\\TenantRun,Stancl\\Tenancy\\Database\\Concerns\\InvalidatesResolverCache",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\HasDataColumn",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "Stancl\\VirtualColumn\\VirtualColumn",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\HasDatabase",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\HasDomains",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\CentralConnection",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\HasInternalKeys",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\TenantRun",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\GeneratesIds",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\InvalidatesResolverCache",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\VirtualColumn\\VirtualColumn",
        "stancl/virtualcolumn",
        ">=1.5.0 <=1.5.0",
        "trait",
        "unknown",
        "free",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\BelongsToTenant",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "Stancl\\Tenancy\\Database\\TenantScope",
        "",
    ),
    (
        "Stancl\\Tenancy\\Database\\Concerns\\BelongsToPrimaryModel",
        "stancl/tenancy",
        ">=3.10.0 <=3.10.1",
        "trait",
        "unknown",
        "Stancl\\Tenancy\\Database\\ParentModelScope",
        "",
    ),
    (
        "Filament\\Resources\\Resource\\Concerns\\BelongsToTenant",
        "filament/filament",
        "any",
        "runtime_scope",
        "unknown",
        "deny-only",
        "",
    ),
];

/// The row of a package class (full name, no leading `\`) in `MODEL_CLASSES`.
fn class_row(class: &str) -> Option<&'static ClassRow> {
    MODEL_CLASSES.iter().find(|r| r.0 == class)
}

/// A class a model whose cast set its source proves may extend directly (`cast_set`): a `base`
/// row.
pub(crate) fn cast_base(class: &str) -> bool {
    class_row(class).is_some_and(|r| r.3 == "base")
}

/// A trait a model whose cast set its source proves may use (`cast_set`): a `trait` row whose
/// cast is known. They add no cast, but `SoftDeletes`, whose one cast `cast_set` adds.
fn cast_trait(class: &str) -> bool {
    class_row(class).is_some_and(|r| r.3 == "trait" && r.4 != "unknown")
}

/// A package's class or trait a model may be built from.
pub(crate) fn known_class(class: &str) -> bool {
    class_row(class).is_some()
}

/// A package's trait a model may use, checked in the version its row gives.
pub(crate) fn known_trait(class: &str) -> bool {
    class_row(class).is_some_and(|r| r.3 == "trait")
}

/// Eloquent's soft-delete trait, the row that casts `DELETED_AT` (`deleted_at`) to `datetime`.
fn soft_deletes(class: &str) -> bool {
    class_row(class).is_some_and(|r| r.4 == "adds deleted_at: datetime")
}

/// The names of the relations the app's code counts (`withCount('posts')`, `withCount(['posts'])`).
fn counted_relations(facts: &Facts) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for file in facts.app_php_files() {
        let Some(file) = facts.parse(&file) else {
            continue;
        };
        let mut look = |e: &Expr| {
            let (Expr::StaticCall { method, args, .. } | Expr::MethodCall { method, args, .. }) = e
            else {
                return;
            };
            if method == "withCount" {
                out.extend(
                    crate::body::counts::counted_names(args)
                        .into_iter()
                        .flatten(),
                );
            }
        };
        let methods = file.classes.iter().flat_map(|c| &c.methods);
        let bodies = methods.chain(&file.functions).flat_map(|f| &f.body);
        for s in bodies.chain(&file.statements) {
            php::visit_stmt(s, &mut look);
        }
    }
    out
}

/// Whether the model `class` soft-deletes its rows by Eloquent's own rules: the trait is in its
/// chain, no class of the chain has a method or a constant of the trait's of its own, and it
/// isn't a user the authentication reads.
fn soft_deleted(facts: &Facts, class: &str) -> bool {
    const OWN: &[&str] = &[
        "bootSoftDeletes",
        "initializeSoftDeletes",
        "forceDelete",
        "forceDeleteQuietly",
        "forceDestroy",
        "performDeleteOnModel",
        "runSoftDelete",
        "restore",
        "restoreQuietly",
        "trashed",
        "isForceDeleting",
        "getDeletedAtColumn",
        "getQualifiedDeletedAtColumn",
        "delete",
        "resolveRouteBinding",
        "resolveRouteBindingQuery",
        "resolveSoftDeletableRouteBinding",
    ];
    let mut found = false;
    let mut queue = vec![class.trim_start_matches('\\').to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(name) = queue.pop() {
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        if soft_deletes(&name) {
            found = true;
        }
        if name.ends_with("Foundation\\Auth\\User") || name.ends_with("Auth\\Authenticatable") {
            return false;
        }
        let Some((_, file)) = facts.class(&name) else {
            continue;
        };
        let Some(c) = file.class(&name) else {
            return false;
        };
        if c.constants.iter().any(|(n, _)| n == "DELETED_AT")
            || c.methods
                .iter()
                .any(|m| OWN.iter().any(|o| m.name.eq_ignore_ascii_case(o)))
        {
            return false;
        }
        queue.extend(
            c.extends
                .iter()
                .chain(&c.traits)
                .map(|x| x.trim_start_matches('\\').to_owned()),
        );
    }
    found
}

/// Eloquent's pivot base, whose key doesn't increment unless the class says so.
pub(crate) const PIVOT: &str = "Illuminate\\Database\\Eloquent\\Relations\\Pivot";

/// Methods whose override changes a model's casts or the key and timestamp columns they cover.
const CAST_METHODS: &[&str] = &[
    "getCasts",
    "hasCast",
    "mergeCasts",
    "initializeHasAttributes",
    "getDates",
    "getKeyName",
    "getKeyType",
    "getIncrementing",
    "usesTimestamps",
    "getCreatedAtColumn",
    "getUpdatedAtColumn",
    "getDeletedAtColumn",
];

/// The namespace of Eloquent's model attributes (Laravel 13).
pub(crate) const ELOQUENT_ATTRIBUTES: &str = "Illuminate\\Database\\Eloquent\\Attributes\\";

/// Eloquent's model attributes that set the key, its type, the timestamps or the date format
/// (`Model::initializeModelAttributes()`, `HasTimestamps::initializeHasTimestamps()`,
/// `HasAttributes::initializeHasAttributes()`): with one, the cast set isn't provable.
const ATTRIBUTES_NOT_PROVABLE: &[&str] = &[
    "Table",
    "WithoutIncrementing",
    "WithoutTimestamps",
    "DateFormat",
];

/// Eloquent's method attributes that make it run the method at boot or at construction
/// (`Model::bootTraits()`): the method may set casts or visibility.
const ATTRIBUTES_RUN: &[&str] = &["Initialize", "Boot"];

/// Eloquent's model attributes that set only what mass assignment reads, `$fillable` and
/// `$guarded`: Laravel 13's `GuardsAttributes::initializeGuardsAttributes()` reads `Fillable`
/// (`Concerns/GuardsAttributes.php:49`), `Unguarded` (`:54`) and `Guarded` (`:57`), and no other
/// framework code reads them. They change neither the cast set nor the visibility, so a model
/// with one keeps both provable; mass assignment itself isn't modelled here.
const ATTRIBUTES_GUARDS: &[&str] = &["Fillable", "Guarded", "Unguarded"];

/// What a model's own attributes (`#[..]` on the class, its methods and its properties) and its
/// hooked properties prove. Every attribute is one of: read exactly (`#[Hidden]`, `#[Visible]`,
/// `#[Appends]` with literal names, merged into `$hidden`, `$visible` and `$appends` as
/// `mergeHidden()`, `mergeVisible()` and `mergeAppends()` do); one that makes the cast set and
/// the visibility not provable (`ATTRIBUTES_NOT_PROVABLE`, `ATTRIBUTES_RUN`); allowed, as
/// changing neither (`attributes::ALLOWED`, on the class `ATTRIBUTES_GUARDS`, and `#[Scope]` on
/// a method: `marks_a_scope`); or any
/// other, on the class, a method, a parameter, a property or a
/// closure in a method's body (`attributes::of_class`), which makes them not provable too,
/// naming it where it stands. A
/// hooked property, and a method named `initialize..` (it may override the initializer of a
/// trait Eloquent runs at construction), make them not provable as well.
pub(crate) struct ModelAttributes {
    pub(crate) hidden: Vec<String>,
    pub(crate) visible: Vec<String>,
    pub(crate) appends: Vec<String>,
    /// Why the cast set and the visibility aren't provable (empty: they may be).
    pub(crate) why: Vec<String>,
}

/// `c`'s own attributes and hooked properties (`ModelAttributes`).
pub(crate) fn model_attributes(c: &php::Class) -> ModelAttributes {
    let mut out = ModelAttributes {
        hidden: Vec::new(),
        visible: Vec::new(),
        appends: Vec::new(),
        why: Vec::new(),
    };
    let eloquent = |name: &str| -> Option<String> {
        name.strip_prefix(ELOQUENT_ATTRIBUTES)
            .filter(|n| !n.contains('\\'))
            .map(str::to_owned)
    };
    let mut read: Vec<String> = Vec::new();
    for (site, a) in crate::attributes::of_class(c) {
        match (&site, eloquent(a.name.as_str()).as_deref()) {
            (Site::Class, Some(n @ ("Hidden" | "Visible" | "Appends"))) => {
                if read.iter().any(|r| r == n) {
                    out.why.push(format!("`#[{n}]` repeated"));
                    continue;
                }
                read.push(n.to_owned());
                match attribute_names(&a.args) {
                    Some(names) => match n {
                        "Hidden" => out.hidden.extend(names),
                        "Visible" => out.visible.extend(names),
                        _ => out.appends.extend(names),
                    },
                    None => out
                        .why
                        .push(format!("`#[{n}]` with arguments that aren't literal names")),
                }
            }
            (Site::Class, Some(n)) if ATTRIBUTES_NOT_PROVABLE.contains(&n) => {
                out.why.push(format!("attribute `#[{n}]`"));
            }
            (Site::Class, Some(n)) if ATTRIBUTES_GUARDS.contains(&n) => {}
            (Site::Method(m), Some(n)) if ATTRIBUTES_RUN.contains(&n) => {
                out.why.push(format!("`{m}()` carries `#[{n}]`"));
            }
            _ if crate::attributes::ALLOWED.contains(&a.name.as_str()) => {}
            _ if marks_a_scope(c, &site, &a) => {}
            _ => out.why.push(site.reason(&a.name)),
        }
    }
    for m in &c.methods {
        if m.name.to_ascii_lowercase().starts_with("initialize")
            && !CAST_METHODS.iter().any(|n| n.eq_ignore_ascii_case(&m.name))
        {
            out.why.push(format!("`{}()` overridden", m.name));
        }
    }
    for h in &c.hooked {
        out.why.push(format!("hooked property `${h}`"));
    }
    out
}

/// The names `#[Hidden(..)]`, `#[Visible(..)]` or `#[Appends(..)]` gives (`...$columns`: a first
/// argument that is an array is the list, else every argument is a name), when each is a literal
/// string: positional, with no spread and no key.
pub(crate) fn attribute_names(args: &[php::Arg]) -> Option<Vec<String>> {
    if args.iter().any(|a| a.spread || a.name.is_some()) {
        return None;
    }
    match args.first().map(|a| &a.value) {
        Some(Expr::Array(items)) => items
            .iter()
            .map(|i| match (i.spread, &i.key, &i.value) {
                (false, None, Expr::Str(v)) => Some(v.clone()),
                _ => None,
            })
            .collect(),
        _ => args
            .iter()
            .map(|a| match &a.value {
                Expr::Str(v) => Some(v.clone()),
                _ => None,
            })
            .collect(),
    }
}

/// Why a column's cast leaves it out of the model: the gap's construct and evidence, and the
/// reason `ir::Model::left_out` gives.
struct CastLeftOut {
    construct: &'static str,
    evidence: String,
    why: String,
}

/// Whether the model is stancl/tenancy's tenant, or uses the traits it keeps its attributes with.
/// `VirtualColumn` spreads the `data` column over the attributes the model reads: any but `id`
/// (`key_in_its_column`) may differ from the column of its name. The package's source isn't read:
/// each class that brings the trait is named here.
pub(crate) fn tenant_model(facts: &Facts, class: &str) -> bool {
    let names = crate::hooks::lineage(facts, class);
    [
        "Stancl\\Tenancy\\Database\\Models\\Tenant",
        "Stancl\\Tenancy\\Database\\Concerns\\HasDataColumn",
        "Stancl\\VirtualColumn\\VirtualColumn",
    ]
    .iter()
    .any(|n| names.contains(*n))
}

/// Whether `VirtualColumn` keeps `id` out of `data`: the package's own `getCustomColumns()` names
/// it, and the app's does in a literal list. Another column the app names isn't sure: PHP reads a
/// key of its name left in `data` first, as a row written before the column was named has.
fn key_in_its_column(facts: &Facts, class: &str) -> bool {
    use crate::hooks::{self, Found, Member};
    const NAME: &str = "getCustomColumns";
    let found = hooks::find(facts, class, Member::Method(NAME), hooks::MODEL);
    if found == Found::Absent {
        return true;
    }
    let [place] = found.places() else {
        return false;
    };
    let method = hooks::method_at(facts, place, NAME);
    match method.as_ref().map(|m| m.body.as_slice()) {
        Some([php::Stmt::Return(_, Some(e))]) => {
            crate::csrf::string_list(e).is_some_and(|names| names.iter().any(|n| n == "id"))
        }
        _ => false,
    }
}

struct Pending {
    php: PhpModel,
    name: String,
    module: String,
    table: Table,
    file: Option<String>,
    source: Option<std::rc::Rc<php::File>>,
    model: ir::Model,
    gaps: Vec<Gap>,
}

const SANCTUM_TOKENS: &str = "Laravel\\Sanctum\\HasApiTokens";
/// The model of a stancl/tenancy tenant, and the trait it takes its connection from.
const TENANT: &str = "Stancl\\Tenancy\\Database\\Models\\Tenant";
const CENTRAL_CONNECTION: &str = "Stancl\\Tenancy\\Database\\Concerns\\CentralConnection";
/// `config()`'s key of the connection stancl/tenancy's own models use.
pub(crate) const CENTRAL_KEY: &str = "tenancy.database.central_connection";

/// The package classes a model read on MySQL may take: none changes how its rows are queried or
/// decoded but `TENANT` (`tenant_model`) and `CENTRAL_CONNECTION` (`central_model`).
const MYSQL_PACKAGES: &[&str] = &[
    SANCTUM_TOKENS,
    TENANT,
    CENTRAL_CONNECTION,
    "Stancl\\Tenancy\\Database\\Concerns\\HasDatabase",
    "Stancl\\Tenancy\\Database\\Concerns\\HasDomains",
];

/// `return config('tenancy.database.central_connection');`
fn returns_central(m: &php::FunctionLike) -> bool {
    let [php::Stmt::Return(_, Some(Expr::Call(name, args)))] = m.body.as_slice() else {
        return false;
    };
    name.trim_start_matches('\\') == "config"
        && args.len() == 1
        && matches!(Expr::positional(args, 0), Some(Expr::Str(key)) if key == CENTRAL_KEY)
}

/// Whether the model's `getConnectionName()` answers the central connection, in a tenant too:
/// its own or its app parent's does, else the package's.
fn central_model(facts: &Facts, class: &str) -> bool {
    use crate::hooks::{self, Found, Member};
    const NAME: &str = "getConnectionName";
    match hooks::find(facts, class, Member::Method(NAME), hooks::MODEL) {
        Found::Own(place) => {
            hooks::method_at(facts, &place, NAME).is_some_and(|m| returns_central(&m))
        }
        Found::Elsewhere(places) => {
            places.len() == 1
                && hooks::method_at(facts, &places[0], NAME).is_some_and(|m| returns_central(&m))
        }
        // stancl/tenancy's classes are known ones: where their source wasn't read, the name they
        // give is absent, not unknown.
        Found::Absent | Found::Unknown(_) => {
            let names = hooks::lineage(facts, class);
            [TENANT, CENTRAL_CONNECTION]
                .iter()
                .any(|n| names.contains(*n))
                && !names.iter().any(|n| {
                    facts
                        .class(n)
                        .is_some_and(|(_, f)| f.class(n).is_some_and(|c| c.method(NAME).is_some()))
                })
        }
    }
}

/// The connection PHP uses for a model whatever the current one is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OwnConnection {
    /// `getConnectionName()` answers this name, or what this setting has: `on()` doesn't change it.
    Method(Result<String, String>),
    /// `protected $connection = 'x'`: `on()` replaces it.
    Property(String),
    /// Code the generator doesn't read says which: where.
    Unread(String),
}

/// The model's own connection, if it has one.
pub(crate) fn own_connection(facts: &Facts, class: &str) -> Option<OwnConnection> {
    use crate::hooks::{self, Found, Member};
    const NAME: &str = "getConnectionName";
    if central_model(facts, class) {
        return Some(OwnConnection::Method(Err(CENTRAL_KEY.to_owned())));
    }
    // A class that wasn't read may have either. What model:show saw says whether one does.
    let elsewhere = |from: &str| {
        let seen = |c: &str| {
            facts
                .models
                .iter()
                .find(|m| m.class == c)?
                .connection
                .clone()
        };
        let own = seen(class)?;
        facts
            .models
            .iter()
            .filter_map(|m| m.connection.as_ref())
            .any(|c| *c != own)
            .then(|| OwnConnection::Unread(from.to_owned()))
    };
    let method = hooks::find(facts, class, Member::Method(NAME), hooks::MODEL);
    if let Some(place) = method.places().first() {
        let read = hooks::method_at(facts, place, NAME).and_then(|m| {
            let [php::Stmt::Return(_, Some(value))] = m.body.as_slice() else {
                return None;
            };
            match value {
                Expr::Null => Some(Ok(String::new())),
                Expr::Str(name) => Some(Ok(name.clone())),
                Expr::Call(f, args) if f == "config" && args.len() == 1 => {
                    match Expr::positional(args, 0) {
                        Some(Expr::Str(key)) => Some(Err(key.clone())),
                        _ => None,
                    }
                }
                _ => None,
            }
        });
        return Some(match read {
            Some(name) if method.places().len() == 1 => OwnConnection::Method(name),
            _ => OwnConnection::Unread(place.at.clone()),
        });
    }
    if let Found::Unknown(from) = &method
        && let Some(own) = elsewhere(from)
    {
        return Some(own);
    }
    if let Some((_, at)) = hooks::set_when_built(facts, class, &["connection"]) {
        return Some(OwnConnection::Unread(at));
    }
    let property = hooks::find(facts, class, Member::Property("connection"), hooks::MODEL);
    if let Some(place) = property.places().first() {
        if property.places().iter().all(|p| p.inert) {
            return None;
        }
        let value = facts
            .class(&place.class)
            .and_then(|(_, file)| file.class(&place.class)?.property("connection").cloned())
            .and_then(|p| p.default);
        return Some(match value {
            Some(Expr::Str(name)) if name.is_empty() => return None,
            Some(Expr::Str(name)) if property.places().len() == 1 => OwnConnection::Property(name),
            _ => OwnConnection::Unread(place.at.clone()),
        });
    }
    match &property {
        Found::Unknown(from) => elsewhere(from),
        _ => None,
    }
}

/// Whether PHP may use another connection than the current one for the model. It doesn't where the
/// model names the one the app's file says is the default, or `mysql` in an app generated for that
/// one, and neither a tenant nor the app's code puts another in its place (`tenancy.rs`).
pub(crate) fn pinned(facts: &Facts, class: &str) -> bool {
    let alone = |name: &str| {
        name.is_empty()
            || ((config::says(facts, "database.default", name)
                || (facts.mysql && name == MYSQL && config::mysql_is_default(facts)))
                && facts.tenancy().tenants.is_none()
                && facts.tenancy().moved.is_none())
    };
    match own_connection(facts, class) {
        None => false,
        Some(OwnConnection::Unread(_)) => true,
        Some(OwnConnection::Property(name) | OwnConnection::Method(Ok(name))) => !alone(&name),
        Some(OwnConnection::Method(Err(key))) => {
            config::connection_name(facts, &key) != ConnectionName::Current
        }
    }
}

/// Whether both models have a connection of their own, and it is the same one: PHP then reads a
/// relation between them there, whatever the current one is.
fn on_one_connection(facts: &Facts, a: &str, b: &str) -> bool {
    use OwnConnection::{Method, Property};
    match (own_connection(facts, a), own_connection(facts, b)) {
        (Some(Method(Err(a))), Some(Method(Err(b)))) => a == b,
        (Some(Method(Ok(a)) | Property(a)), Some(Method(Ok(b)) | Property(b))) => {
            a == b && !a.is_empty()
        }
        _ => false,
    }
}

/// The connection whose settings the generator reads (`config::mysql_settings`).
const MYSQL: &str = "mysql";

/// Whether the model says `protected $connection = 'mysql'`, and that is the app's default.
fn names_mysql(facts: &Facts, class: &str) -> bool {
    own_connection(facts, class) == Some(OwnConnection::Property(MYSQL.to_owned()))
        && config::mysql_is_default(facts)
}

/// Why the rows of a model with a connection of its own aren't read on MySQL: only `mysql` has the
/// settings that are compared with PHP's.
fn mysql_connection_unread(facts: &Facts, class: &str) -> Option<String> {
    use OwnConnection::{Method, Property, Unread};
    if central_model(facts, class) || names_mysql(facts, class) {
        return None;
    }
    let Some(own) = own_connection(facts, class) else {
        use crate::hooks::{self, Member};
        let property = hooks::find(facts, class, Member::Property("connection"), hooks::MODEL);
        let at = property.places().first()?.at.clone();
        return Some(format!("a `$connection` without a name ({at})"));
    };
    Some(match own {
        Property(name) if name == MYSQL => {
            "the connection `mysql`, which isn't known to be the app's default".to_owned()
        }
        Property(name) => {
            format!("the connection `{name}`: the settings of `mysql` alone are read")
        }
        Method(_) => "a connection that `getConnectionName()` gives".to_owned(),
        Unread(at) => format!("a connection that code computes ({at})"),
    })
}

/// The isolated facts workspace boots on SQLite.
fn on_default_connection(p: &Pending) -> bool {
    p.php
        .connection
        .as_deref()
        .is_none_or(|c| matches!(c, "mysql" | "sqlite"))
}

/// Require the ordinary Eloquent lookup, encoding and deletion paths.
/// A `$connection` other than `mysql` cannot use the default pool.
fn mysql_standard_model(facts: &Facts, p: &Pending) -> bool {
    // Sanctum adds token operations, not query hooks. Continue the walk so an
    // unknown trait alongside it still disqualifies the model.
    let (sources, outside) = app_classes_for_query(facts, &p.php.class, MYSQL_PACKAGES);
    let chain: Lineage = sources
        .into_iter()
        .map(|(path, name, file)| (name, path, file))
        .collect();
    const HOOKS: &[&str] = &[
        "all",
        "orderBy",
        "upsert",
        "get",
        "first",
        "toArray",
        "jsonSerialize",
        "serializeDate",
        "resolveRouteBinding",
        "resolveRouteBindingQuery",
        "delete",
        "performDeleteOnModel",
        "setKeysForSaveQuery",
        "touchOwners",
    ];
    let named = names_mysql(facts, &p.php.class);
    on_default_connection(p)
        && outside.is_none()
        && standard_query_hooks(&chain, true, p.model.central)
        && chain.iter().all(|(class, _, file)| {
            file.class(class).is_some_and(|c| {
                (named || c.property("connection").is_none())
                    && !c.hooked.iter().any(|p| p == "connection")
                    && !HOOKS.iter().any(|name| c.method(name).is_some())
            })
        })
}

/// Why the rows of a model aren't read on MySQL: only complete row layouts compared against PHP
/// on this collation are.
fn mysql_unread(facts: &Facts, p: &Pending) -> Option<String> {
    let why = if p.table.primary_key != ["id"] {
        "a primary key that isn't `id`".to_owned()
    } else if p.table.mysql_collation.as_deref() != Some("utf8mb4_unicode_ci") {
        "a collation other than utf8mb4_unicode_ci".to_owned()
    } else if let Some(why) = mysql_connection_unread(facts, &p.php.class) {
        why
    } else if !on_default_connection(p) {
        "a connection other than the app's default".to_owned()
    } else if !mysql_standard_model(facts, p) {
        "a model with query methods of its own".to_owned()
    } else if p.model.central
        && config::connection_name(facts, CENTRAL_KEY) != ConnectionName::Named
    {
        // PHP reads the current connection without a name: the tenant's, in a tenant.
        format!("a central connection that `config('{CENTRAL_KEY}')` doesn't name")
    } else if tenant_model(facts, &p.php.class) {
        let text = p.model.fields.iter().any(|f| {
            f.name == "id"
                && matches!(f.cast.as_deref(), None | Some("string"))
                && f.ty == FieldType::Text
                && !f.hidden
        });
        if text {
            return None;
        }
        "a tenant whose `id` isn't text".to_owned()
    } else if let Some(gap) = p.gaps.iter().find(|g| {
        // The model holds the column's text and leaves it out of its JSON, on every database.
        !matches!(
            g.construct.as_str(),
            "encrypted cast" | "attribute accessor/mutator"
        )
    }) {
        gap.construct.clone()
    } else if let Some((name, _)) = p.model.left_out.first() {
        format!("`{name}`")
    } else if p.model.fields.len() != p.table.columns.len() {
        "columns the model doesn't list".to_owned()
    } else {
        let columns: Vec<String> = p
            .model
            .fields
            .iter()
            .zip(&p.table.columns)
            .filter(|(field, col)| !mysql_column(field, col))
            .map(|(_, col)| format!("`{}` {}", col.name, col.ty))
            .collect();
        if columns.is_empty() {
            return None;
        }
        columns.join(", ")
    };
    Some(format!("unverified MySQL model values: {why}"))
}

fn mysql_column(field: &ir::Field, col: &Column) -> bool {
    field.column.as_deref().unwrap_or(&field.name) == col.name
        && match col.name.as_str() {
            "id" if crate::mysql::integer(&col.ty) => {
                col.auto_increment && field.ty == FieldType::I64
            }
            // Without a date cast PHP holds the text as stored: every use of the
            // column answers 501 by its name, the other columns of the row don't.
            _ if crate::mysql::temporal(&col.ty) => {
                field.ty == FieldType::Timestamp
                    && field
                        .uncast_time
                        .as_ref()
                        .is_none_or(|u| u.unknown.is_none())
            }
            "password" if field.hidden => {
                field.ty == FieldType::PasswordHash && col.ty.starts_with("varchar(")
            }
            _ if crate::mysql::integer(&col.ty) => {
                match field
                    .cast
                    .as_deref()
                    .map(str::to_ascii_lowercase)
                    .as_deref()
                {
                    None | Some("int" | "integer") => {
                        matches!(field.ty, FieldType::I16 | FieldType::I32 | FieldType::I64)
                    }
                    Some("bool" | "boolean") => field.ty == FieldType::Bool,
                    _ => false,
                }
            }
            _ if col.ty == "date" => {
                field.ty == FieldType::Date
                    && field
                        .uncast_time
                        .as_ref()
                        .is_none_or(|u| u.unknown.is_none())
            }
            // PHP reads a DECIMAL as text, and a FLOAT or DOUBLE as a float.
            _ if crate::mysql::decimal(&col.ty).is_some() && field.scale.is_none() => {
                field.ty == FieldType::Decimal
            }
            _ if field.ty == FieldType::F64 => true,
            _ if matches!(field.ty, FieldType::Enum(_)) => col.ty.starts_with("varchar("),
            _ if col.ty == "json" => {
                field.json_text
                    || (field.ty == FieldType::Json && field.cast.as_deref() == Some("array"))
            }
            _ => {
                field
                    .cast
                    .as_deref()
                    .is_none_or(|c| c.eq_ignore_ascii_case("encrypted"))
                    && field.ty == FieldType::Text
                    && (col.ty.starts_with("varchar(")
                        || field.mysql_char
                        || matches!(
                            col.ty.as_str(),
                            "text" | "tinytext" | "mediumtext" | "longtext"
                        ))
            }
        }
}

/// Whether the database keeps a row in `owner` for every value of the foreign key `col`, and
/// Eloquent finds it: a constraint, to a model that doesn't hide deleted rows. By a collation
/// MySQL's constraint also accepts a text that differs in case, and PHP matches the loaded rows
/// by their exact text: only whole numbers are sure there.
fn always_owned(driver: Driver, table: &Table, col: &Column, owner: &Pending, key: &str) -> bool {
    (driver != Driver::MySql || crate::mysql::integer(&col.ty))
        && !owner.model.soft
        && table.foreign_keys.iter().any(|f| {
            f.columns == [col.name.as_str()]
                && f.foreign_table == owner.table.name
                && f.foreign_columns == [key]
        })
}

pub fn analyze(facts: &Facts, schema: &DbSchema, driver: Driver) -> Output {
    analyze_with(facts, schema, driver, false, |_| None)
}

/// Loading a model decodes every selected column, even when the handler only
/// uses its key. Rust cannot decode a PostgreSQL NUMERIC or a SQLite INTEGER
/// stored by numeric affinity as f64. Go reads the column through its text.
pub(crate) fn analyze_rust(facts: &Facts, schema: &DbSchema, driver: Driver) -> Output {
    analyze_with(facts, schema, driver, true, |p| {
        if driver == Driver::MySql {
            return None;
        }
        let field = p.model.fields.iter().find(|f| {
            f.ty == FieldType::F64
                && p.table.columns.iter().any(|c| {
                    c.name == f.column.as_deref().unwrap_or(&f.name)
                        && matches!(
                            c.ty.split('(').next().unwrap_or("").trim(),
                            "numeric" | "decimal"
                        )
                })
        })?;
        let column = field.column.as_deref().unwrap_or(&field.name);
        Some(format!(
            "`{}.{column}`: the numeric column needs PHP's (float) of its text",
            p.table.name
        ))
    })
}

/// A model can replace Eloquent's dynamic dispatch or customize the builder
/// before any of our filters run. Check the app's parents and traits too.
/// Framework implementations are outside this walk (see [`app_lineage`]).
fn standard_aggregate_query(facts: &Facts, class: &str) -> bool {
    app_lineage(facts, class).is_ok_and(|lineage| standard_query_hooks(&lineage, false, false))
}

/// Whether the boot method `m` of `class` only registers what runs when a row is written: a read
/// never calls it, and a write of the model checks its events (`tx::observers`, `tx::boot_hooks`).
fn boots_write_events(class: &str, m: &php::FunctionLike) -> bool {
    let name = m.name.to_ascii_lowercase();
    // An own `boot()` replaces the framework's, which boots the traits.
    name.starts_with("boot")
        && !matches!(name.as_str(), "boot" | "boottraits" | "bootifnotbooted")
        && m.body.iter().all(|s| {
            matches!(s, php::Stmt::Expr(_, Expr::StaticCall { class: on, method, .. })
                if on == class
                    && crate::model_events::MODEL_EVENTS.contains(&method.as_str())
                    && !crate::model_events::READ_EVENTS.contains(&method.as_str()))
        })
}

/// `events`: a model whose boot methods only register write events is a standard one.
fn standard_query_hooks(
    lineage: &[(String, String, std::rc::Rc<php::File>)],
    events: bool,
    central: bool,
) -> bool {
    const HOOKS: &[&str] = &[
        "count",
        "exists",
        "where",
        "query",
        "__call",
        "__callStatic",
        "__construct",
        "boot",
        "booted",
        "booting",
        "bootTraits",
        "bootIfNotBooted",
        "initializeTraits",
        "scopeCount",
        "scopeExists",
        "scopeWhere",
        "scopeQuery",
        "hasNamedScope",
        "callNamedScope",
        "getGlobalScopes",
        "registerGlobalScopes",
        "newQuery",
        "newQueryWithoutScopes",
        "newModelQuery",
        "newEloquentBuilder",
        "newBaseQueryBuilder",
        "resolveBuilderClass",
        "getTable",
        "getConnection",
        "getConnectionName",
        "resolveConnection",
    ];
    !lineage.is_empty()
        && lineage.iter().all(|(name, _, file)| {
            let Some(c) = file.class(name) else {
                return false;
            };
            c.property("builder").is_none()
                && !c.hooked.iter().any(|p| p == "builder")
                && !HOOKS.iter().any(|hook| {
                    c.method(hook).is_some_and(|m| {
                        !(events && boots_write_events(name, m))
                            && !(central && *hook == "getConnectionName" && returns_central(m))
                    })
                })
                && !c.methods.iter().any(|m| {
                    let quiet = events && boots_write_events(name, m);
                    let name = m.name.to_ascii_lowercase();
                    c.kind == php::ClassKind::Trait
                        && !quiet
                        && (name.starts_with("boot") || name.starts_with("initialize"))
                })
        })
}

/// An aggregate can use a typed table without ever decoding the model. Expose
/// only the integer key and ordinary integer/double columns whose physical
/// database type agrees with the binding. A numeric cast is never such a column.
fn aggregate_table(p: &Pending, driver: Driver) -> Option<ir::Model> {
    let mut model = p.model.clone();
    model.fields.retain(|f| {
        let name = f.column.as_deref().unwrap_or(&f.name);
        let Some(column) = p.table.columns.iter().find(|c| c.name == name) else {
            return false;
        };
        let native = match driver {
            Driver::Postgres => pg_type(&column.ty),
            Driver::MySql => crate::mysql::field_type(&column.ty),
            Driver::Sqlite => sqlite_type(&column.ty),
        };
        matches!(
            f.ty,
            FieldType::I16 | FieldType::I32 | FieldType::I64 | FieldType::F64
        ) && native.as_ref() == Some(&f.ty)
    });
    let [key] = p.table.primary_key.as_slice() else {
        return None;
    };
    let usable = model.fields.iter().any(|f| {
        (f.key || f.name == "id")
            && f.column.as_deref().unwrap_or(&f.name) == key
            && !f.nullable
            && matches!(f.ty, FieldType::I16 | FieldType::I32 | FieldType::I64)
    });
    usable.then_some(model)
}

/// A fallback scan only visits conventional model directories. Name concrete
/// Eloquent classes missing from model:show without guessing their columns or
/// making them available to the generated app. Follow source inheritance only.
fn missing_model_units(facts: &Facts) -> Vec<Unit> {
    if !facts.scanned_models {
        return Vec::new();
    }
    let mut classes = BTreeMap::new();
    for path in facts.model_sources() {
        let Some(file) = facts.parse(&path) else {
            continue;
        };
        for class in &file.classes {
            if let Some(parent) = &class.extends {
                classes.insert(
                    class.fqn.clone(),
                    (
                        parent.trim_start_matches('\\').to_owned(),
                        class.modifiers.iter().any(|m| m == "abstract"),
                        format!("{path}:{}", class.line),
                    ),
                );
            }
        }
    }
    let known: BTreeSet<_> = facts.models.iter().map(|m| m.class.as_str()).collect();
    let mut units = Vec::new();
    for (name, (parent, abstract_class, source)) in &classes {
        if *abstract_class || known.contains(name.as_str()) {
            continue;
        }
        let mut base = parent.as_str();
        let mut seen = BTreeSet::new();
        while seen.insert(base) {
            if cast_base(base) || known.contains(base) {
                units.push(
                    Unit::new(Kind::Model, format!("model:{name}"), Status::KeptInPhp)
                        .source(Some(source.clone()))
                        .reason(format!(
                            "PHPStan did not run and the fallback scan has no model:show data for {name}. Collect PHP facts with PHPStan to verify the model."
                        )),
                );
                break;
            }
            let Some((next, ..)) = classes.get(base) else {
                break;
            };
            base = next;
        }
    }
    units
}

fn analyze_with(
    facts: &Facts,
    schema: &DbSchema,
    driver: Driver,
    own_cells: bool,
    keep: impl Fn(&Pending) -> Option<String>,
) -> Output {
    let morph_map = morph_map(facts);
    let mut units = missing_model_units(facts);
    let mut taken = BTreeSet::new();

    // Struct names: the class basename, made unique by prefixing namespace segments.
    let mut classes: Vec<&PhpModel> = facts.models.iter().collect();
    classes.sort_by(|a, b| a.class.cmp(&b.class));
    let mut basenames: BTreeMap<String, usize> = BTreeMap::new();
    for m in &classes {
        *basenames
            .entry(names::type_name(names::basename(&m.class)))
            .or_default() += 1;
    }

    let mut pending: Vec<Pending> = Vec::new();
    let mass_assignment = crate::model_writes::app_wide(facts);
    for m in classes {
        let base = names::type_name(names::basename(&m.class));
        let name = if basenames[&base] > 1 {
            let segments: Vec<&str> = m.class.split('\\').collect();
            let prefix = segments
                .len()
                .checked_sub(2)
                .map(|i| names::type_name(segments[i]))
                .unwrap_or_default();
            names::unique(format!("{prefix}{base}"), &mut taken)
        } else {
            names::unique(base, &mut taken)
        };
        let unit_id = format!("model:{}", m.class);
        let Some(table) = schema.table(&m.table).cloned() else {
            units.push(
                Unit::new(Kind::Model, unit_id, Status::KeptInPhp).reason(format!(
                    "its table `{}` isn't in the database schema that was read",
                    m.table
                )),
            );
            continue;
        };
        // The facts don't say which of the two databases the model reads.
        if driver == Driver::MySql && schema.differs(&m.table) {
            units.push(
                Unit::new(Kind::Model, unit_id, Status::KeptInPhp).reason(format!(
                    "its table `{}` has other columns in the tenant's database than in the central one",
                    m.table
                )),
            );
            continue;
        }
        let file = m.file.clone().or_else(|| facts.class_file(&m.class));
        let source = file.as_deref().and_then(|f| facts.parse(f));
        let module = names::ident(&name);
        let morph_name = morph_map
            .iter()
            .find(|(_, class)| *class == m.class)
            .map(|(alias, _)| alias.clone())
            .unwrap_or_else(|| m.class.clone());
        let columns = table.columns.iter().map(|c| c.name.clone()).collect();
        let writes = crate::model_writes::of(facts, m, columns, &mass_assignment);
        pending.push(Pending {
            php: m.clone(),
            name: name.clone(),
            module,
            table,
            file,
            source,
            model: ir::Model {
                class: m.class.clone(),
                name,
                module: String::new(),
                table: m.table.clone(),
                morph_name,
                fields: Vec::new(),
                relations: Vec::new(),
                notes: Vec::new(),
                authenticatable: false,
                left_out: Vec::new(),
                writes: Box::new(writes),
                soft: false,
                central: false,
                pinned: false,
            },
            gaps: Vec::new(),
        });
    }

    let mut enums: BTreeMap<String, ir::EnumType> = BTreeMap::new();
    let mut enum_names = taken.clone();
    // A `timestamp with time zone` column maps only where the app's zone is a fixed 'UTC'.
    let fixed_utc = fixed_utc(facts);

    // Columns.
    for p in &mut pending {
        p.model.module = p.module.clone();
        let location = p.file.clone();
        let attrs: BTreeMap<&str, &crate::facts::PhpAttribute> = p
            .php
            .attributes
            .iter()
            .map(|a| (a.name.as_str(), a))
            .collect();
        let pk = &p.table.primary_key;
        let key_column = match pk.as_slice() {
            [single] => Some(single.clone()),
            _ => None,
        };
        if key_column.is_none() && !p.table.columns.iter().any(|c| c.name == "id") {
            p.gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "model without a single-column primary key".to_owned(),
                location: location.clone(),
                evidence: format!(
                    "`{}` has the primary key ({}); the generator handles models with one key column",
                    p.table.name,
                    pk.join(", ")
                ),
                bridge: None,
            });
        }
        // The casts of the columns model:show didn't list: the model's own, when its source
        // proves them.
        let set = p.source.as_deref().map_or_else(
            || Err("no source for the model".to_owned()),
            |f| cast_set(f, &p.php.class),
        );
        // Their visibility: the model's own, when its source proves it.
        let shown = p.source.as_deref().map_or_else(
            || Err("no source for the model".to_owned()),
            |f| visibility_set(f, &p.php.class),
        );
        let mut field_names = BTreeSet::new();
        for column in &p.table.columns {
            let attr = attrs.get(column.name.as_str()).copied();
            // A column with a PHP accessor or mutator (model:show's cast `accessor` or
            // `attribute`; for a column model:show didn't report, one the model's own source
            // declares): PHP reads or writes its value through code that isn't translated, so
            // the model leaves it out, and a read, a write, or a JSON of the model that shows it
            // fails closed. The key column keeps its field.
            let accessor = match attr.and_then(|a| a.cast.as_deref()) {
                Some(c @ ("accessor" | "attribute")) => Some(c),
                Some(_) => None,
                None if attr.is_none() => p
                    .source
                    .as_deref()
                    .and_then(|f| source_accessor(f, &p.model.class, &column.name)),
                None => None,
            };
            if let Some(kind) = accessor
                && key_column.as_deref() != Some(column.name.as_str())
            {
                let why = format!(
                    "PHP reads or writes it through the model's accessor or mutator (`{kind}`), which isn't translated"
                );
                p.gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "column with a PHP accessor or mutator".to_owned(),
                    location: location.clone(),
                    evidence: format!(
                        "`{}.{}`: {why}; the field is left out",
                        p.table.name, column.name
                    ),
                    bridge: None,
                });
                p.model.left_out.push((column.name.clone(), why));
                continue;
            }
            let at = format!("`{}.{}`", p.table.name, column.name);
            let (cast, confirmed) = match column_cast(
                &p.table.name,
                column,
                attr,
                p.source.as_deref(),
                &p.php.class,
                &set,
            ) {
                Ok(decided) => decided,
                Err(left) => {
                    p.gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: left.construct.to_owned(),
                        location: location.clone(),
                        evidence: left.evidence,
                        bridge: None,
                    });
                    p.model.left_out.push((column.name.clone(), left.why));
                    continue;
                }
            };
            // The visibility of a column model:show didn't list: the model's literal `$hidden`
            // and `$visible`, when its source proves them.
            let mut hidden = attr.is_some_and(|a| a.hidden);
            if attr.is_none() {
                match &shown {
                    Ok(s) => hidden = s.hides(&column.name),
                    Err(reasons) => {
                        let why = format!("{VISIBILITY_NOT_PROVABLE}: {reasons}");
                        p.gaps.push(Gap {
                            class: GapClass::NotYet,
                            construct: VISIBILITY_NOT_PROVABLE.to_owned(),
                            location: location.clone(),
                            evidence: format!(
                                "{at}: model:show didn't list it and the model's visibility isn't provable from its source ({reasons}), so whether PHP's JSON shows it isn't known; the field is left out"
                            ),
                            bridge: None,
                        });
                        p.model.left_out.push((column.name.clone(), why));
                        continue;
                    }
                }
            }
            let zoned = driver == Driver::Postgres
                && !column.user_defined
                && with_time_zone(&column.ty)
                && !fixed_utc;
            let typed = if zoned {
                Ok((None, None))
            } else {
                field_type(
                    driver,
                    column,
                    cast.as_deref(),
                    confirmed,
                    facts,
                    &mut enums,
                    &mut enum_names,
                )
            };
            let (ty, note) = match typed {
                Ok(typed) => typed,
                Err(why) => {
                    p.gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: if confirmed {
                            CAST_NOT_EXACT
                        } else {
                            UNCONFIRMED_CAST
                        }
                        .to_owned(),
                        location: location.clone(),
                        evidence: format!("{at}: {why}; the field is left out"),
                        bridge: None,
                    });
                    p.model.left_out.push((column.name.clone(), why));
                    continue;
                }
            };
            let Some(mut ty) = ty else {
                let (evidence, why) = if zoned {
                    let why = format!(
                        "a `{}` column, and `config('app.timezone')` is not a fixed UTC literal",
                        column.ty
                    );
                    (
                        format!(
                            "`{}.{}`: {why}: PHP writes the app zone's wall clock to it and reads it back with the connection's offset, which the generated code doesn't keep yet; the field is left out",
                            p.table.name, column.name
                        ),
                        why,
                    )
                } else {
                    (
                        format!(
                            "`{}.{}`: no mapping for this column type yet; the field is left out",
                            p.table.name, column.name
                        ),
                        if column.user_defined {
                            format!("the user-defined type `{}`", column.ty)
                        } else {
                            format!("the column type `{}`, which isn't mapped yet", column.ty)
                        },
                    )
                };
                p.gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: format!("column type `{}`", column.ty),
                    location: location.clone(),
                    evidence,
                    bridge: None,
                });
                p.model.left_out.push((column.name.clone(), why));
                continue;
            };
            // A security cast's column stays out of JSON: PHP serializes the decrypted value,
            // which the model doesn't hold; a `hashed` one (a `PasswordHash`, which laravel-rust
            // never serializes) too. The JSON of a model whose such column PHP serializes fails
            // closed (`T::secure_serialized`).
            let secure = cast.as_deref().and_then(secure_cast);
            if matches!(
                secure,
                Some(SecureCast::Encrypted | SecureCast::NotModelled)
            ) {
                hidden = true;
            }
            if ty == FieldType::PasswordHash {
                hidden = true;
            }
            if let Some(note) = note {
                p.model.notes.push(note.clone());
                if note.contains("encrypted") {
                    hidden = true;
                    p.gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "encrypted cast".to_owned(),
                        location: location.clone(),
                        evidence: note,
                        bridge: None,
                    });
                }
            }
            let mut name = names::ident(&column.name);
            if RESERVED.contains(&name.as_str()) {
                name = format!("{name}_column");
            }
            let name = names::unique(name, &mut field_names);
            if key_column.as_deref() == Some(column.name.as_str()) && column.name != "id" {
                // keep the declared type for keys
            }
            if matches!(ty, FieldType::Bool) && column.auto_increment {
                ty = FieldType::I64;
            }
            let uncast_time = matches!(
                ty,
                FieldType::Timestamp | FieldType::DateTime | FieldType::Date
            )
            .then(|| {
                uncast_time(
                    driver,
                    &ty,
                    &column.ty,
                    &column.name,
                    cast.as_deref().filter(|_| attr.is_some()),
                    cast.as_deref().filter(|_| attr.is_none()),
                    attr.is_some(),
                    facts,
                    &p.model.class,
                )
            })
            .flatten();
            // A PostgreSQL float column without a cast: PDO fetches it as text on PHP 8.3 and as
            // a float from 8.4, so its value is read as PHP reads it only where the app's PHP
            // range settles that.
            let version_read = (driver == Driver::Postgres && cast.is_none())
                .then(|| match ty {
                    FieldType::F64 => facts.php_range.gap(&crate::php_range::FLOAT8_FETCH),
                    FieldType::F32 => facts.php_range.gap(&crate::php_range::FLOAT4_FETCH),
                    _ => None,
                })
                .flatten();
            // A PostgreSQL `real` column, with a cast or without: PHP reads it through float4's
            // text, which the generated model doesn't hold as PHP does, so its write, its value
            // in a query and a read of it answer 501 (`ir::Field::real4`) whatever the app's PHP
            // range settles about its fetch.
            let real4 = driver == Driver::Postgres
                && matches!(
                    column
                        .ty
                        .split('(')
                        .next()
                        .unwrap_or(column.ty.as_str())
                        .trim(),
                    "real" | "float4"
                );
            let json_text = cast.is_none()
                && ty == FieldType::Text
                && matches!(
                    column.ty.trim().to_ascii_lowercase().as_str(),
                    "json" | "jsonb"
                );
            let scale = (driver == Driver::MySql && ty == FieldType::F64)
                .then(|| crate::mysql::decimal(&column.ty))
                .flatten()
                .map(|(_, scale)| scale);
            // PHP reads a FLOAT as a double as well, of six digits.
            let four = driver == Driver::MySql && column.ty.starts_with("float");
            if four && ty == FieldType::F32 {
                ty = FieldType::F64;
            }
            let number = match (&ty, crate::mysql::decimal(&column.ty)) {
                _ if driver != Driver::MySql => None,
                (FieldType::Decimal | FieldType::F64, Some((_, scale))) => {
                    i32::try_from(scale).ok()
                }
                (FieldType::F64, None) => Some(if four { -2 } else { -1 }),
                _ => None,
            };
            let mysql_char = driver == Driver::MySql && column.ty.starts_with("char(");
            let mysql_float = own_cells && (four || scale.is_some());
            let sqlite_tiny = own_cells
                && driver == Driver::Sqlite
                && column.ty.trim().eq_ignore_ascii_case("tinyint(1)")
                && key_column.as_deref() != Some(column.name.as_str())
                && column.name != "id"
                && matches!(ty, FieldType::I64 | FieldType::Bool);
            p.model.fields.push(ir::Field {
                column: (name != column.name).then(|| column.name.clone()),
                ty,
                nullable: column.nullable,
                has_default: !column.auto_increment && column.default.is_some(),
                key: key_column.as_deref() == Some(column.name.as_str()) && column.name != "id",
                hidden,
                doc: None,
                cast,
                uncast_time,
                version_read,
                real4,
                sqlite_tiny,
                mysql_float,
                mysql_char,
                scale,
                number,
                json_text,
                name,
            });
        }
        // A column model:show reported that the schema read hasn't got (its migration failed
        // there): the model can't hold it either.
        for a in &p.php.attributes {
            if a.column && !p.table.columns.iter().any(|c| c.name == a.name) {
                p.gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "column missing from the database schema".to_owned(),
                    location: location.clone(),
                    evidence: format!(
                        "`{}.{}`: model:show reported the column, the database schema that was read hasn't got it; the field is left out",
                        p.table.name, a.name
                    ),
                    bridge: None,
                });
                p.model.left_out.push((
                    a.name.clone(),
                    "absent from the database schema that was read".to_owned(),
                ));
            }
        }
        // The attributes PHP appends to the model's JSON: a JSON of the model fails closed
        // (`T::json_extras`).
        for name in appended(facts, &p.php) {
            p.gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "appended attribute (accessor in $appends)".to_owned(),
                location: location.clone(),
                evidence: format!(
                    "`{name}` is computed by a PHP accessor and serialized with the model; accessor bodies aren't translated into models yet"
                ),
                bridge: None,
            });
        }
        for a in &p.php.attributes {
            // A column's accessor or mutator leaves the column out (above), the key's aside.
            if a.appended || (a.column && key_column.as_deref() != Some(a.name.as_str())) {
                continue;
            }
            if a.cast.as_deref() == Some("accessor") || a.cast.as_deref() == Some("attribute") {
                p.gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "attribute accessor/mutator".to_owned(),
                    location: location.clone(),
                    evidence: format!("`{}` has a PHP accessor or mutator", a.name),
                    bridge: None,
                });
            }
        }
        if let Some(src) = &p.source
            && let Some(class) = src.class(&p.php.class)
        {
            if class
                .traits
                .iter()
                .any(|t| soft_deletes(t.trim_start_matches('\\')))
            {
                p.model.notes.push(
                    "PHP applies `SoftDeletes` to this model. The generated queries leave out the rows whose `deleted_at` is set; do the same in the ones you write."
                        .to_owned(),
                );
            }
            if class.traits.iter().any(|t| {
                t.contains("Tenancy")
                    || t.contains("BelongsToTenant")
                    || t.contains("CentralConnection")
            }) {
                p.model.notes.push(format!(
                    "Uses tenancy traits ({}): stancl/tenancy has no counterpart in the generated app; queries aren't scoped to a tenant.",
                    class.traits.iter().filter(|t| t.contains("Tenan") || t.contains("Central")).cloned().collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if let Some(conn) = &p.php.connection
            && conn != "sqlite"
            && conn != "pgsql"
            && conn != "mysql"
        {
            p.model.notes.push(format!(
                "PHP reads it on the `{conn}` connection; the struct uses the default connection. A use of the model on a connection the generated application doesn't set up answers 501."
            ));
        }
    }

    // A model that carries an attribute the generator doesn't read exactly stays in PHP
    // (`kept_by_attributes`), its reason first, as it holds whatever model:show lists; so does
    // one a global scope may reach (`global_scope`), and one whose key column it leaves out
    // (`kept_without_key`).
    let sites = ScopeSites::read(facts);
    let mut kept = BTreeMap::new();
    let mut query_only = Vec::new();
    for p in &mut pending {
        p.model.soft = soft_deleted(facts, &p.php.class)
            && p.model.fields.iter().any(|f| {
                f.name == "deleted_at"
                    && f.nullable
                    && f.uncast_time.is_none()
                    && matches!(f.ty, FieldType::Timestamp | FieldType::DateTime)
            });
        p.model.central = central_model(facts, &p.php.class);
        p.model.pinned = pinned(facts, &p.php.class);
        if tenant_model(facts, &p.php.class) {
            let key = key_in_its_column(facts, &p.php.class);
            for f in std::mem::take(&mut p.model.fields) {
                if key && f.name == "id" {
                    p.model.fields.push(f);
                } else {
                    p.model.left_out.push((
                        f.name,
                        "stancl/tenancy reads a tenant's attributes from its `data` column"
                            .to_owned(),
                    ));
                }
            }
        }
    }
    pending.retain(|p| {
        match kept_by_attributes(facts, &p.php.class, &p.table.name)
            .or_else(|| global_scope(facts, &sites, &p.php.class, p.model.soft))
            .or_else(|| kept_without_key(facts, p))
            .or_else(|| {
                (driver == Driver::MySql)
                    .then(|| mysql_unread(facts, p))
                    .flatten()
            })
            .or_else(|| {
                // No model event fires for an aggregate either.
                let why = crate::model_events::kept(facts, &p.php.class).or_else(|| keep(p))?;
                // The checks above also apply to aggregates. Keep this descriptor
                // out of the model registry, relation graph and implicit bindings.
                if driver != Driver::MySql
                    && standard_aggregate_query(facts, &p.php.class)
                    && let Some(table) = aggregate_table(p, driver)
                {
                    query_only.push(table);
                }
                Some(why)
            }) {
            None => true,
            Some(why) => {
                let mut unit = Unit::new(
                    Kind::Model,
                    format!("model:{}", p.php.class),
                    Status::KeptInPhp,
                )
                .source(p.file.clone())
                .reason(why.clone());
                unit.gaps = p.gaps.clone();
                units.push(unit);
                kept.insert(p.php.class.clone(), why);
                false
            }
        }
    });
    let structs: BTreeMap<String, String> = pending
        .iter()
        .map(|p| (p.php.class.clone(), p.name.clone()))
        .collect();

    // Relations.
    let by_class: BTreeMap<String, usize> = pending
        .iter()
        .enumerate()
        .map(|(i, p)| (p.php.class.clone(), i))
        .collect();
    // (child index, morph name) -> parents (index)
    let mut morph_groups: BTreeMap<(usize, String), BTreeSet<usize>> = BTreeMap::new();
    // Each morph-one and morph-many: (parent index, its method, child index, morph name).
    let mut morph_links: Vec<(usize, String, usize, String)> = Vec::new();
    // The child's own morph-to method, when it is modelled.
    let mut morph_methods: BTreeMap<(usize, String), String> = BTreeMap::new();
    let mut relations: Vec<Vec<ir::Relation>> = vec![Vec::new(); pending.len()];
    let mut gaps: Vec<Vec<Gap>> = vec![Vec::new(); pending.len()];
    let morph_field = |morph: &str| {
        if own_cells {
            names::shown_ident(morph)
        } else {
            names::ident(morph)
        }
    };
    // The foreign key columns that hold a value and whose row may be missing all the same.
    let mut unowned: Vec<BTreeSet<String>> = vec![BTreeSet::new(); pending.len()];
    for (i, p) in pending.iter().enumerate() {
        let mut rel_names = p
            .model
            .fields
            .iter()
            .map(|f| f.name.clone())
            .collect::<BTreeSet<_>>();
        for rel in &p.php.relations {
            let location = p.file.clone();
            let gap = |construct: &str, evidence: String| Gap {
                class: GapClass::NotYet,
                construct: construct.to_owned(),
                location: location.clone(),
                evidence,
                bridge: None,
            };
            // PHP reads both sides on the owner's own connection when it has one, and the related
            // models on theirs when they have. The generated relation names no connection: it is
            // modelled where both have the same, and each query of it names that
            // (`body_central.rs`).
            let related = by_class.get(&rel.related).map(|r| &pending[*r].model);
            let plain = matches!(rel.kind.as_str(), "BelongsTo" | "HasOne" | "HasMany");
            if (p.model.pinned || related.is_some_and(|m| m.pinned))
                && !(plain && on_one_connection(facts, &p.php.class, &rel.related))
            {
                gaps[i].push(gap(
                    if p.model.central || related.is_some_and(|m| m.central) {
                        "relation of a model on the central connection"
                    } else {
                        "relation of a model with a connection of its own"
                    },
                    format!("`{}::{}()`", names::basename(&p.php.class), rel.name),
                ));
                continue;
            }
            // A key column the model `pi` leaves out: the relation would name a field the
            // generated model hasn't got, so it isn't modelled (`left_out_key`).
            let left_key = |pi: usize, column: &str| {
                left_out_key(&pending[pi], column).map(|why| {
                    gap(
                        "relation whose key column the model leaves out",
                        format!(
                            "`{}::{}()`: `{}.{column}` is left out ({why})",
                            names::basename(&p.php.class),
                            rel.name,
                            pending[pi].table.name
                        ),
                    )
                })
            };
            let call = p
                .source
                .as_ref()
                .and_then(|s| s.class(&p.php.class))
                .and_then(|c| c.method(&rel.name))
                .and_then(relation_call);
            // Another method than Eloquent's own (a helper of the app's) takes its own arguments.
            let call = call.filter(|c| {
                !relation_keys::modelled(&rel.kind) || relation_keys::builds(&c.method, &rel.kind)
            });
            let Some(call) = call else {
                gaps[i].push(gap(
                    "relation whose definition isn't a plain `return $this->...()`",
                    format!("`{}::{}()`", names::basename(&p.php.class), rel.name),
                ));
                continue;
            };
            // An order the definition gives (v0.11): `orderBy('col')`, `orderBy('col', 'desc')`,
            // `orderByDesc('col')`, `latest()`, `oldest()` (with a column or `created_at`).
            let mut order: Vec<(String, bool)> = Vec::new();
            let mut extra = None;
            for (m, a) in call.chain.iter().zip(&call.chain_args) {
                match (m.as_str(), a.as_slice()) {
                    ("withTimestamps" | "withPivot" | "as", _) => {}
                    ("orderBy", [Expr::Str(c)]) => order.push((c.clone(), false)),
                    ("orderBy", [Expr::Str(c), Expr::Str(d)])
                        if d.eq_ignore_ascii_case("asc") || d.eq_ignore_ascii_case("desc") =>
                    {
                        order.push((c.clone(), d.eq_ignore_ascii_case("desc")));
                    }
                    ("orderByDesc", [Expr::Str(c)]) => order.push((c.clone(), true)),
                    ("latest", []) => order.push(("created_at".to_owned(), true)),
                    ("oldest", []) => order.push(("created_at".to_owned(), false)),
                    ("latest", [Expr::Str(c)]) => order.push((c.clone(), true)),
                    ("oldest", [Expr::Str(c)]) => order.push((c.clone(), false)),
                    _ => {
                        extra = Some(m.clone());
                        break;
                    }
                }
            }
            if !order.is_empty() && !matches!(rel.kind.as_str(), "HasMany" | "HasOne") {
                extra = call
                    .chain
                    .iter()
                    .find(|m| m.starts_with("order") || *m == "latest" || *m == "oldest")
                    .cloned();
            }
            if let Some(extra) = extra {
                gaps[i].push(gap(
                    "filtered or customised relation",
                    format!(
                        "`{}::{}()` chains `->{extra}()`; only plain relations are mapped so far",
                        names::basename(&p.php.class),
                        rel.name
                    ),
                ));
                continue;
            }
            let related = by_class.get(&rel.related).copied();
            let key = relation_keys::php_snake(&rel.name);
            let mut field = names::unique(
                names::ident(if own_cells { &key } else { &rel.name }),
                &mut rel_names,
            );
            // Laravel Rust names a loaded relation in the JSON after its field, and Laravel Go
            // loads it by the snake case of its own (`match`, not Rust's `match_`).
            if own_cells && field == names::ident(&key) {
                field = names::shown_ident(&key);
            } else if !own_cells && field == names::ident(&rel.name) {
                field.truncate(field.trim_end_matches('_').len());
            }
            let kind = rel.kind.as_str();
            let at = format!("`{}::{}()`", names::basename(&p.php.class), rel.name);
            // It takes no other name: `crate_` where PHP shows `crate`. A morph-to field has its own
            // check (`morph_refusal`).
            let shown = field.trim_start_matches("r#") == key;
            if own_cells && !shown && kind != "MorphTo" {
                gaps[i].push(gap(
                    "relation whose name can't be a field",
                    format!("{at}: its JSON would show it as `{field}`"),
                ));
                continue;
            }
            let keys = match relation_keys::bind(kind, &call.args) {
                Ok(keys) => keys,
                Err(why) => {
                    gaps[i].push(gap(
                        "relation with computed key arguments",
                        format!("{at} {why}"),
                    ));
                    continue;
                }
            };
            // What PHP joins on is the call's arguments and the models' own key names, unless
            // the app replaces one of the methods Eloquent asks.
            let own = relation_keys::overridden(
                facts,
                &p.php.class,
                &[
                    call.method.as_str(),
                    "getForeignKey",
                    "joiningTable",
                    "joiningTableSegment",
                ],
            )
            .or_else(|| {
                relation_keys::overridden(
                    facts,
                    &rel.related,
                    &["getForeignKey", "joiningTableSegment"],
                )
            });
            if let Some(why) = own {
                gaps[i].push(gap(
                    "relation whose keys the app's own method picks",
                    format!("{at}: {why}"),
                ));
                continue;
            }
            // The relation's name in PHP, when the call gives another than the method's.
            if let Some(name) = keys.get("relation").filter(|n| *n != rel.name) {
                gaps[i].push(gap(
                    "relation under another name",
                    format!("{at} names its relation `{name}`"),
                ));
                continue;
            }
            // The key names of this model and of the related one, as PHP's `getKeyName()`.
            let key_names = relation_keys::key_name(facts, &p.php.class)
                .and_then(|own| Ok((own, relation_keys::key_name(facts, &rel.related)?)));
            let (own_key, related_key) = match key_names {
                Ok(names) => names,
                Err(why) => {
                    gaps[i].push(gap(
                        "relation on a key whose name isn't known",
                        format!("{at}: {why}"),
                    ));
                    continue;
                }
            };
            // A key column the table hasn't got: PHP's query fails on it, and the generated
            // model has no field for it.
            let absent = |table: &Table, column: &str| {
                (!table.columns.iter().any(|c| c.name == column)).then(|| {
                    gap(
                        "relation whose key column isn't in the schema",
                        format!("{at}: `{}.{column}`", table.name),
                    )
                })
            };
            match kind {
                "BelongsTo" | "HasOne" | "HasMany" | "BelongsToMany" => {
                    let Some(ri) = related else {
                        gaps[i].push(gap(
                            "relation to a model that wasn't generated",
                            format!("`{}::{}()` -> `{}`", names::basename(&p.php.class), rel.name, rel.related),
                        ));
                        continue;
                    };
                    let target = pending[ri].name.clone();
                    let mut args = Vec::new();
                    let optional;
                    let mut joined = None;
                    let mut pivot = None;
                    match kind {
                        "BelongsTo" => {
                            let fk = keys.get("foreignKey").map_or_else(
                                || relation_keys::foreign_key(&rel.name, &related_key),
                                str::to_owned,
                            );
                            let owner = keys.get("ownerKey").unwrap_or(&related_key).to_owned();
                            let Some(col) = p.table.columns.iter().find(|c| c.name == fk) else {
                                gaps[i].extend(absent(&p.table, &fk));
                                continue;
                            };
                            if let Some(g) = absent(&pending[ri].table, &owner)
                                .or_else(|| left_key(i, &fk))
                                .or_else(|| left_key(ri, &owner))
                            {
                                gaps[i].push(g);
                                continue;
                            }
                            optional = col.nullable;
                            if own_cells
                                && !col.nullable
                                && !p.table.primary_key.contains(&fk)
                                && !always_owned(driver, &p.table, col, &pending[ri], &owner)
                            {
                                unowned[i].insert(fk.clone());
                            }
                            if fk != format!("{field}_id") {
                                args.push(("foreign_key".to_owned(), field_of(&p.model, &fk)));
                            }
                            if owner != "id" || key_column(&pending[ri]) != "id" {
                                args.push((
                                    "owner_key".to_owned(),
                                    field_of(&pending[ri].model, &owner),
                                ));
                            }
                            joined = Some((fk, owner));
                        }
                        "HasOne" | "HasMany" => {
                            let fk = keys.get("foreignKey").map_or_else(
                                || {
                                    relation_keys::foreign_key(
                                        names::basename(&p.php.class),
                                        &own_key,
                                    )
                                },
                                str::to_owned,
                            );
                            let local = keys.get("localKey").unwrap_or(&own_key).to_owned();
                            if let Some(g) = absent(&pending[ri].table, &fk)
                                .or_else(|| absent(&p.table, &local))
                                .or_else(|| left_key(ri, &fk))
                                .or_else(|| left_key(i, &local))
                            {
                                gaps[i].push(g);
                                continue;
                            }
                            if fk != format!("{}_id", names::snake(&p.name)) {
                                args.push((
                                    "foreign_key".to_owned(),
                                    field_of(&pending[ri].model, &fk),
                                ));
                            }
                            if local != "id" || key_column(p) != "id" {
                                args.push(("local_key".to_owned(), field_of(&p.model, &local)));
                            }
                            joined = Some((fk, local));
                            optional = true;
                        }
                        _ => {
                            // The generated relation joins on both models' own keys.
                            let parent = keys.get("parentKey").unwrap_or(&own_key);
                            let other = keys.get("relatedKey").unwrap_or(&related_key);
                            if parent != key_column(p) || other != key_column(&pending[ri]) {
                                gaps[i].push(gap(
                                    "many-to-many relation on another key than the models' own",
                                    format!(
                                        "{at} joins on `{}.{parent}` and `{}.{other}`",
                                        p.table.name, pending[ri].table.name
                                    ),
                                ));
                                continue;
                            }
                            let table = keys.get("table").map_or_else(
                                || relation_keys::joining_table(&p.php.class, &rel.related),
                                str::to_owned,
                            );
                            let fpk = keys.get("foreignPivotKey").map_or_else(
                                || {
                                    relation_keys::foreign_key(
                                        names::basename(&p.php.class),
                                        &own_key,
                                    )
                                },
                                str::to_owned,
                            );
                            let rpk = keys.get("relatedPivotKey").map_or_else(
                                || {
                                    relation_keys::foreign_key(
                                        names::basename(&rel.related),
                                        &related_key,
                                    )
                                },
                                str::to_owned,
                            );
                            let pivot_table = schema
                                .table(&table)
                                .filter(|_| driver != Driver::MySql || !schema.differs(&table));
                            let Some(pivot_table) = pivot_table else {
                                gaps[i].push(gap(
                                    "relation whose pivot table isn't in the schema",
                                    format!("{at}: `{table}`"),
                                ));
                                continue;
                            };
                            if let Some(g) = absent(pivot_table, &fpk).or_else(|| absent(pivot_table, &rpk)) {
                                gaps[i].push(g);
                                continue;
                            }
                            if fpk == rpk {
                                gaps[i].push(gap(
                                    "many-to-many relation with one pivot column for both keys",
                                    format!("{at}: `{table}.{fpk}`"),
                                ));
                                continue;
                            }
                            pivot = Some(join_table(&call, pivot_table, &fpk, &rpk, driver, [parent, other]));
                            let (ra, rb) = (names::snake(&p.name), names::snake(&target));
                            let mut rpair = [ra.clone(), rb.clone()];
                            rpair.sort();
                            if table != rpair.join("_") {
                                args.push(("table".to_owned(), table));
                            }
                            if fpk != format!("{ra}_id") {
                                args.push(("foreign_join_key".to_owned(), fpk));
                            }
                            if rpk != format!("{rb}_id") {
                                args.push(("related_join_key".to_owned(), rpk));
                            }
                            optional = false;
                        }
                    }
                    let rk = match kind {
                        "BelongsTo" => RelationKind::BelongsTo,
                        "HasOne" => RelationKind::HasOne,
                        "HasMany" => RelationKind::HasMany,
                        _ => RelationKind::BelongsToMany,
                    };
                    relations[i].push(ir::Relation {
                        kind: rk,
                        field,
                        target,
                        optional: optional && matches!(rk, RelationKind::BelongsTo | RelationKind::HasOne),
                        args,
                        morph_field: None,
                        php_name: rel.name.clone(),
                        keys: joined,
                        order: order.clone(),
                        counted: false,
                        pivot,
                    });
                }
                "MorphMany" | "MorphOne" => {
                    let (Some(ri), Some(morph)) = (related, keys.get("name").map(str::to_owned)) else {
                        gaps[i].push(gap("morph relation to a model that wasn't generated", format!("`{}::{}()`", names::basename(&p.php.class), rel.name)));
                        continue;
                    };
                    if ["type", "id", "localKey"].iter().any(|k| keys.get(k).is_some())
                        || own_key != key_column(p)
                    {
                        gaps[i].push(gap("morph relation with custom columns", at));
                        continue;
                    }
                    if let Some(g) = left_key(ri, &format!("{morph}_type")).or_else(|| left_key(ri, &format!("{morph}_id"))) {
                        gaps[i].push(g);
                        continue;
                    }
                    morph_groups.entry((ri, morph.clone())).or_default().insert(i);
                    morph_links.push((i, rel.name.clone(), ri, morph.clone()));
                    relations[i].push(ir::Relation {
                        kind: if kind == "MorphMany" { RelationKind::MorphMany } else { RelationKind::MorphOne },
                        field,
                        target: pending[ri].name.clone(),
                        optional: kind == "MorphOne",
                        args: Vec::new(),
                        morph_field: Some((pending[ri].name.clone(), morph_field(&morph))),
                        php_name: rel.name.clone(),
                        keys: None,
                        order: Vec::new(),
                        counted: false,
                        pivot: None,
                    });
                }
                "MorphTo" => {
                    // Built below from the parents that point at it.
                    // Its columns are the snake case of its name, the method's by default.
                    let name = keys.get("name").unwrap_or(&rel.name);
                    let morph = relation_keys::php_snake(name);
                    if ["type", "id", "ownerKey"].iter().any(|k| keys.get(k).is_some())
                        || name != rel.name
                    {
                        gaps[i].push(gap("morph relation with custom columns", at));
                        continue;
                    }
                    if let Some(g) = left_key(i, &format!("{morph}_type")).or_else(|| left_key(i, &format!("{morph}_id"))) {
                        gaps[i].push(g);
                        continue;
                    }
                    morph_groups.entry((i, morph.clone())).or_default();
                    morph_methods.insert((i, morph), rel.name.clone());
                }
                other => gaps[i].push(gap(
                    &format!("{other} relation"),
                    format!("`{}::{}()`: the generator maps belongs-to, has-one, has-many, belongs-to-many and the morph-one/many/to relations", names::basename(&p.php.class), rel.name),
                )),
            }
        }
    }

    // Morph enums and `morph_to` fields.
    let mut morphs = Vec::new();
    for ((child, morph), parents) in &morph_groups {
        if parents.is_empty() {
            gaps[*child].push(Gap {
                class: GapClass::NotYet,
                construct: "morph-to relation with no known parents".to_owned(),
                location: pending[*child].file.clone(),
                evidence: format!(
                    "No generated model declares a morphMany or morphOne relation to `{}::{morph}`, so the generator cannot determine its parent models.",
                    pending[*child].name
                ),
                bridge: None,
            });
            continue;
        }
        // The child's `#[morph_to]` field, which every parent's relation names. Where it can't be
        // written, no parent's relation is modelled either.
        let field = morph_field(morph);
        let refused = morph_refusal(
            &pending,
            *child,
            morph,
            &field,
            parents,
            &relations[*child],
            morph_methods.contains_key(&(*child, morph.clone())),
        );
        if let Some((construct, evidence)) = refused {
            for (parent, method, ..) in morph_links
                .iter()
                .filter(|(_, _, c, m)| c == child && m == morph)
            {
                relations[*parent].retain(|r| r.php_name != *method);
                gaps[*parent].push(Gap {
                    class: GapClass::NotYet,
                    construct: "morph relation whose other side isn't modelled".to_owned(),
                    location: pending[*parent].file.clone(),
                    evidence: format!(
                        "`{}::{method}()`: {construct}: {evidence}",
                        pending[*parent].name
                    ),
                    bridge: None,
                });
            }
            let method = morph_methods
                .get(&(*child, morph.clone()))
                .map_or_else(|| morph.clone(), |m| format!("{m}()"));
            gaps[*child].push(Gap {
                class: GapClass::NotYet,
                construct: construct.to_owned(),
                location: pending[*child].file.clone(),
                evidence: format!("`{}::{method}`: {evidence}", pending[*child].name),
                bridge: None,
            });
            continue;
        }
        let type_col = format!("{morph}_type");
        let id_col = format!("{morph}_id");
        let nullable = |column: &str| {
            let columns = &pending[*child].table.columns;
            columns.iter().any(|c| c.name == column && c.nullable)
        };
        let optional = nullable(&type_col) || nullable(&id_col);
        let enum_name = names::unique(
            format!("{}{}", pending[*child].name, names::type_name(morph)),
            &mut enum_names,
        );
        let variants: Vec<(String, String)> = parents
            .iter()
            .map(|&pi| (pending[pi].name.clone(), pending[pi].name.clone()))
            .collect();
        morphs.push(ir::MorphEnum {
            name: enum_name.clone(),
            module: pending[*child].module.clone(),
            variants,
        });
        if let Some(f) = pending[*child]
            .model
            .fields
            .iter_mut()
            .find(|f| f.name == names::ident(&type_col))
        {
            f.ty = FieldType::MorphType(enum_name.clone());
        }
        relations[*child].push(ir::Relation {
            kind: RelationKind::MorphTo,
            field,
            target: enum_name,
            optional,
            args: Vec::new(),
            morph_field: None,
            php_name: morph_methods
                .get(&(*child, morph.clone()))
                .unwrap_or(morph)
                .clone(),
            keys: None,
            order: Vec::new(),
            counted: false,
            pivot: None,
        });
    }

    let counted = counted_relations(facts);
    let mut models = Vec::new();
    for (i, mut p) in pending.into_iter().enumerate() {
        p.model.relations = std::mem::take(&mut relations[i]);
        for r in &mut p.model.relations {
            r.counted = counted.contains(&r.php_name);
            // PHP answers `null` for a missing row. Laravel Rust fails to load it, unless the
            // relation and the field of its foreign key are both an `Option`.
            r.optional |= r.kind == RelationKind::BelongsTo
                && r.keys
                    .as_ref()
                    .is_some_and(|(fk, _)| unowned[i].contains(fk));
        }
        for f in &mut p.model.fields {
            f.nullable |= unowned[i].contains(f.column.as_deref().unwrap_or(&f.name));
        }
        p.gaps.extend(std::mem::take(&mut gaps[i]));
        // The user model of config/auth.php's provider: Laravel Rust's session guard needs it to
        // derive `Authenticatable` (laravel-rust docs/authentication.md, "Registering the
        // session guard"), with the hashed password and the remember token. The derive requires
        // both fields (laravel-rust-http-macros 0.1.5 `authenticatable.rs`): a model without a
        // `remember_token` field doesn't derive it, and the guard middleware of the app's routes
        // answers 501 (`routes::analyze`).
        if p.model.class == auth_model(facts)
            && !p.model.pinned
            && p.model
                .fields
                .iter()
                .any(|f| f.name == "password" && f.ty == FieldType::PasswordHash && !f.nullable)
        {
            if p.model
                .fields
                .iter()
                .any(|f| f.name == "remember_token" && f.ty == FieldType::Text)
            {
                p.model.authenticatable = true;
                for f in &mut p.model.fields {
                    if f.name == "remember_token" && f.ty == FieldType::Text {
                        f.ty = FieldType::RememberToken;
                    }
                }
            } else {
                let why = match p.model.left_out.iter().find(|(c, _)| c == "remember_token") {
                    Some((_, why)) => {
                        format!("`{}.remember_token` is left out ({why})", p.table.name)
                    }
                    None => format!("`{}` has no text `remember_token` column", p.table.name),
                };
                p.model.notes.push(format!(
                    "The app's user model doesn't derive `Authenticatable`: {why}, and the derive needs it. The app registers no session guard, so its `auth`, `guest` and `verified` routes answer 501."
                ));
            }
        }
        let status = if p.gaps.is_empty() {
            Status::Generated
        } else {
            Status::Partial
        };
        let mut unit = Unit::new(Kind::Model, format!("model:{}", p.php.class), status)
            .file(format!("src/models/{}.rs", p.module))
            .source(p.file.clone())
            .detail("fields", p.model.fields.len())
            .detail("relations", p.model.relations.len());
        for n in &p.model.notes {
            unit = unit.reason(n.clone());
        }
        unit.gaps = p.gaps.clone();
        units.push(unit);
        models.push(p.model);
    }
    Output {
        models,
        query_only,
        enums: enums.into_values().collect(),
        morphs,
        units,
        structs,
        kept,
    }
}

/// Why the `#[morph_to]` field `field` of `child` (the morph `morph` of `parents`) isn't written:
/// the gap's construct and evidence. Laravel Rust reads the morph from the fields
/// `<field>_type` and `<field>_id`, and every model of its enum has the id field's key type.
fn morph_refusal(
    pending: &[Pending],
    child: usize,
    morph: &str,
    field: &str,
    parents: &BTreeSet<usize>,
    relations: &[ir::Relation],
    declared: bool,
) -> Option<(&'static str, String)> {
    let c = &pending[child];
    if !declared && c.php.relations.iter().any(|r| r.kind == "MorphTo") {
        return Some((
            "morph-to relation that isn't modelled",
            format!("`{}` has no plain morph-to for `{morph}`", c.name),
        ));
    }
    let (type_col, id_col) = (format!("{morph}_type"), format!("{morph}_id"));
    let held = |column: &str| {
        c.model
            .fields
            .iter()
            .find(|f| f.column.as_deref().unwrap_or(&f.name) == column)
    };
    let (Some(ty), Some(id)) = (held(&type_col), held(&id_col)) else {
        return Some((
            "morph relation whose columns aren't in the schema",
            format!("`{}.{type_col}` / `{id_col}`", c.table.name),
        ));
    };
    if c.model.fields.iter().any(|f| f.name == field)
        || relations.iter().any(|r| r.field == field)
        || ty.name != format!("{field}_type")
        || id.name != format!("{field}_id")
    {
        return Some((
            "morph-to field name taken",
            format!("`{field}` can't be a field of `{}`", c.name),
        ));
    }
    let other = parents.iter().map(|&pi| &pending[pi]).find(|p| {
        let key = p.model.fields.iter().find(|f| f.key);
        key.or_else(|| p.model.fields.iter().find(|f| f.name == "id"))
            .is_none_or(|k| k.ty != id.ty)
    })?;
    Some((
        "morph relation whose key types differ",
        format!(
            "`{}.{id_col}` hasn't the type of `{}.{}`",
            c.table.name,
            other.table.name,
            key_column(other)
        ),
    ))
}

/// The column the generated model `p` has for its key: the table's own single key, else `id`.
fn key_column(p: &Pending) -> &str {
    p.model
        .fields
        .iter()
        .find(|f| f.key)
        .map_or("id", |f| f.column.as_deref().unwrap_or(&f.name))
}

/// Why PHP keeps the model `p`: the model has no key column (the single primary key column, else
/// `id`) or leaves it out, and a generated model needs one: Laravel Rust's `#[model]` doesn't
/// compile without, Laravel Go's `model.Query` panics. `None`: it keeps its key.
fn kept_without_key(facts: &Facts, p: &Pending) -> Option<String> {
    let key = match p.table.primary_key.as_slice() {
        [single] => single.as_str(),
        _ if p.table.columns.iter().any(|c| c.name == "id") => "id",
        [] => {
            return Some(format!(
                "its table `{}` has no primary key and no `id` column, and a generated model needs one key column",
                p.table.name
            ));
        }
        several => {
            return Some(format!(
                "its table `{}` has the primary key ({}) and no `id` column, and a generated model needs one key column",
                p.table.name,
                several.join(", ")
            ));
        }
    };
    // `$model->id`, its JSON and what is keyed on it read the accessor's value; the row is found by
    // the column's.
    let reported = p.php.attributes.iter().find(|a| a.name == key);
    let accessor = matches!(
        reported.and_then(|a| a.cast.as_deref()),
        Some("accessor" | "attribute")
    ) || source_chain(facts, &p.php.class)
        .iter()
        .any(|(_, class, file)| source_accessor(file, class, key).is_some());
    if accessor {
        return Some(format!(
            "PHP reads or writes its key `{}.{key}` through the model's accessor or mutator, which isn't translated",
            p.table.name
        ));
    }
    if let Some((_, why)) = p.model.left_out.iter().find(|(c, _)| c == key) {
        return Some(format!(
            "its key `{}.{key}` is left out ({why}), and a generated model needs one",
            p.table.name
        ));
    }
    // A table's `id` column beside another key: the generated code reads a model's `id`
    // (`fresh()`, `refresh()`, `save()`, the upserts), which the struct hasn't got once the
    // column is left out.
    let (_, why) = p.model.left_out.iter().find(|(c, _)| c == "id")?;
    Some(format!(
        "its column `{}.id` is left out ({why}), and the generated code reads a model's `id`",
        p.table.name
    ))
}

/// Whether `a` is Eloquent's `#[Scope]` on a protected method of `c`: it only names a local
/// scope, which a query reads where it calls it (`body_scope.rs`).
fn marks_a_scope(c: &php::Class, site: &Site, a: &php::Attr) -> bool {
    a.args.is_empty()
        && a.name.strip_prefix(ELOQUENT_ATTRIBUTES) == Some("Scope")
        && matches!(site, Site::Method(name) if c.method(name).is_some_and(|m| {
            m.visibility == php::Visibility::Protected && !m.is_static
        }))
}

/// Eloquent's attributes that leave a model generated when its own class carries them: read
/// exactly (`#[Hidden]`, `#[Visible]`, `#[Appends]`: `model_attributes`), changing neither the
/// cast set, the visibility nor what the generator translates (`ATTRIBUTES_GUARDS`), or read
/// with the model's events (`#[ObservedBy]`).
const ATTRIBUTES_KEPT_GENERATED: &[&str] = &[
    "Hidden",
    "Visible",
    "Appends",
    "Fillable",
    "Guarded",
    "Unguarded",
    "ObservedBy",
];

/// Why PHP keeps the model `class` (table `table`) for its attributes: its class, a method, a
/// property or a parameter of it, or a parent or a trait of the app's own
/// (`attributes::of_class` on each), carries an attribute the generator doesn't read exactly.
/// Every attribute keeps the model in PHP but `attributes::ALLOWED` anywhere,
/// `ATTRIBUTES_KEPT_GENERATED` on the model's own class, a `#[Table]` there that names only
/// the table the facts give, and `#[Scope]` on a protected method of it (`marks_a_scope`);
/// exact support comes per attribute. So does a `$refreshes` that isn't empty (`refreshes`), the
/// property `#[Refreshes]` fills. `None`: none does.
fn kept_by_attributes(facts: &Facts, class: &str, table: &str) -> Option<String> {
    let class = class.trim_start_matches('\\');
    let mut names = vec![class.to_owned()];
    names.extend(facts.ancestors(class));
    let mut seen = BTreeSet::new();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < names.len() {
        let name = names[i].clone();
        i += 1;
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some((_, file)) = facts.class(&name) else {
            continue;
        };
        let Some(c) = file.class(&name) else {
            continue;
        };
        names.extend(
            c.traits
                .iter()
                .map(|t| t.trim_start_matches('\\').to_owned()),
        );
        for (site, a) in crate::attributes::of_class(c) {
            if crate::attributes::ALLOWED.contains(&a.name.as_str()) {
                continue;
            }
            if name == class && site == Site::Class {
                let eloquent = a
                    .name
                    .strip_prefix(ELOQUENT_ATTRIBUTES)
                    .filter(|n| !n.contains('\\'));
                if eloquent.is_some_and(|n| ATTRIBUTES_KEPT_GENERATED.contains(&n)) {
                    continue;
                }
                if eloquent == Some("Table") && table_named(&a.args) == Some(table) {
                    continue;
                }
            }
            if name == class && marks_a_scope(c, &site, &a) {
                continue;
            }
            let why = site.reason(&a.name);
            out.push(if name == class {
                why
            } else {
                format!("{why} (in `{name}`)")
            });
        }
    }
    out.extend(refreshes(facts, class));
    (!out.is_empty()).then(|| {
        format!(
            "it carries {}, which the generator doesn't read exactly",
            out.join(", ")
        )
    })
}

/// The model `class`'s `$refreshes` (Laravel 13.33), unless it is empty: the columns Eloquent reads
/// again after every save, which the generated code doesn't. PHP uses the nearest declaration, so
/// an empty array on the class hides its parent's. A value that isn't a literal array counts as
/// not empty, and so does a method of the class, a parent or a trait that writes the property.
fn refreshes(facts: &Facts, class: &str) -> Option<String> {
    let mut declared = false;
    let mut seen = BTreeSet::new();
    let mut levels = vec![class.to_owned()];
    levels.extend(facts.ancestors(class));
    for level in levels {
        // The class and its traits, theirs included: PHP refuses two that differ.
        let mut here = false;
        let mut names = vec![level];
        while let Some(name) = names.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some((_, file)) = facts.class(&name) else {
                continue;
            };
            let Some(c) = file.class(&name) else {
                continue;
            };
            names.extend(
                c.traits
                    .iter()
                    .map(|t| t.trim_start_matches('\\').to_owned()),
            );
            let within = if name == class {
                String::new()
            } else {
                format!(" (in `{name}`)")
            };
            if !declared {
                let empty =
                    c.properties.iter().find(|p| p.name == "refreshes").map(
                        |p| matches!(&p.default, Some(Expr::Array(items)) if items.is_empty()),
                    );
                let hooked = c.hooked.iter().any(|h| h == "refreshes");
                if empty == Some(false) || hooked {
                    return Some(format!("a `$refreshes` that isn't empty{within}"));
                }
                here |= empty.is_some();
            }
            for m in &c.methods {
                let mut writes = false;
                for s in &m.body {
                    php::visit_stmt(s, &mut |e| {
                        writes |= matches!(e, Expr::Assign { target, .. }
                            if writes_prop(target, "refreshes"));
                    });
                }
                if writes {
                    return Some(format!("a `$refreshes` that `{}()` sets{within}", m.name));
                }
            }
        }
        declared |= here;
    }
    None
}

/// Why a package class isn't checked in an app without a composer.lock.
const NO_LOCK: &str = "no composer.lock to verify the package version";

/// Eloquent's attribute that names a model's global scopes.
const SCOPED_BY: &str = "Illuminate\\Database\\Eloquent\\Attributes\\ScopedBy";

/// Filament's panel builder, the type of a panel provider's `panel()` parameter.
const FILAMENT_PANEL: &str = "Filament\\Panel";

/// Filament's resource base class: a resource names its model in `$model`.
const FILAMENT_RESOURCE: &str = "Filament\\Resources\\Resource";

/// An `addGlobalScope()` call in the app: the class it names (`None`: a variable or an object
/// gives it), the method, its file, and the class whose method makes it.
struct ScopeCall {
    class: Option<String>,
    method: String,
    file: String,
    within: Option<String>,
}

/// Filament's panel tenancy: `->tenant()` in a panel provider's `panel(Panel $panel)` under
/// app/Providers/.
struct Panel {
    /// The provider's file.
    provider: String,
    /// Its resources' models, each with its resource; `Err`: why every model is reached.
    models: Result<BTreeMap<String, String>, &'static str>,
}

/// What may add a global scope to a model from outside its own classes, read once from the app's
/// app/, routes/ and bootstrap/, and what its package classes are checked against.
struct ScopeSites {
    calls: Vec<ScopeCall>,
    panel: Option<Panel>,
    /// Installed versions, falling back to locked versions by package name.
    versions: Option<BTreeMap<String, String>>,
    /// Why laravel/framework's classes aren't checked: the Laravel version php-facts records
    /// (`generator.laravel`) is missing, doesn't parse or is outside `SUPPORTED_LARAVEL`.
    laravel: Option<String>,
}

impl ScopeSites {
    fn read(facts: &Facts) -> ScopeSites {
        let mut calls = Vec::new();
        let mut provider: Option<String> = None;
        let mut resources: Vec<(String, Option<String>)> = Vec::new();
        for rel in facts.app_php_files() {
            if !["app/", "routes/", "bootstrap/"]
                .iter()
                .any(|d| rel.starts_with(d))
            {
                continue;
            }
            let Some(file) = facts.parse(&rel) else {
                continue;
            };
            let mut bodies: Vec<(Option<&str>, &[php::Stmt])> =
                vec![(None, file.statements.as_slice())];
            bodies.extend(file.functions.iter().map(|f| (None, f.body.as_slice())));
            for c in &file.classes {
                bodies.extend(
                    c.methods
                        .iter()
                        .map(|m| (Some(c.fqn.as_str()), m.body.as_slice())),
                );
                if provider.is_none()
                    && rel.starts_with("app/Providers/")
                    && c.methods.iter().any(|m| {
                        m.name.eq_ignore_ascii_case("panel")
                            && m.params.iter().any(|p| {
                                p.hint.as_deref().map(|h| h.trim_start_matches('\\'))
                                    == Some(FILAMENT_PANEL)
                            })
                            && calls_tenant(&m.body)
                    })
                {
                    provider = Some(rel.clone());
                }
                if rel.starts_with("app/")
                    && c.kind == php::ClassKind::Class
                    && facts.ancestors(&c.fqn).last().map(String::as_str) == Some(FILAMENT_RESOURCE)
                {
                    let model = c
                        .property("model")
                        .filter(|p| p.is_static)
                        .and_then(|p| match &p.default {
                            Some(Expr::ClassName(m)) => Some(m.trim_start_matches('\\').to_owned()),
                            _ => None,
                        });
                    resources.push((c.fqn.clone(), model));
                }
            }
            for (within, body) in bodies {
                for (class, method) in scope_calls(body) {
                    calls.push(ScopeCall {
                        class,
                        method,
                        file: rel.clone(),
                        within: within.map(str::to_owned),
                    });
                }
            }
        }
        let panel = provider.map(|provider| {
            let models = if resources.is_empty() {
                Err("no resource of it is found")
            } else if resources.iter().any(|(_, m)| m.is_none()) {
                Err("a resource's `$model` isn't a literal class")
            } else {
                Ok(resources
                    .iter()
                    .filter_map(|(r, m)| Some((m.clone()?, r.clone())))
                    .collect())
            };
            Panel { provider, models }
        });
        let versions = package_versions(facts);
        let laravel = match facts.laravel_version.as_deref() {
            None => Some(format!(
                "php-facts records no Laravel version (`generator.laravel`) to check Eloquent's classes against the supported range `{SUPPORTED_LARAVEL}`"
            )),
            Some(v) => match in_range(SUPPORTED_LARAVEL, v) {
                Some(true) => None,
                Some(false) => Some(format!(
                    "php-facts records Laravel {v}, outside the supported range `{SUPPORTED_LARAVEL}`"
                )),
                None => Some(format!(
                    "php-facts records Laravel `{v}`, not a version to check against the supported range `{SUPPORTED_LARAVEL}`"
                )),
            },
        };
        ScopeSites {
            calls,
            panel,
            versions,
            laravel,
        }
    }
}

/// Start with the lock for source-only apps. Both Composer 1's array and Composer 2's
/// object describe the versions actually running, even if the lock has changed since install.
fn package_versions(facts: &Facts) -> Option<BTreeMap<String, String>> {
    use serde_json::Value;
    let lock = std::fs::read(facts.app_dir.join("composer.lock")).ok();
    let mut versions = BTreeMap::new();
    if let Some(bytes) = &lock {
        let json: Value = serde_json::from_slice(bytes).unwrap_or_default();
        for key in ["packages", "packages-dev"] {
            for p in json[key].as_array().into_iter().flatten() {
                if let (Some(name), Some(version)) = (p["name"].as_str(), p["version"].as_str()) {
                    versions.insert(name.to_owned(), version.to_owned());
                }
            }
        }
    }
    let path = facts.app_dir.join("vendor/composer/installed.json");
    if !path.try_exists().ok()? {
        return lock.map(|_| versions);
    }
    // An unreadable installed version must never inherit a checked version from the lock.
    let bytes = std::fs::read(path).ok()?;
    let installed: Value = serde_json::from_slice(&bytes).ok()?;
    for p in installed["packages"]
        .as_array()
        .or_else(|| installed.as_array())?
    {
        let name = p["name"].as_str()?;
        let version = p["version"].as_str().unwrap_or("unknown");
        versions.insert(name.to_owned(), version.to_owned());
    }
    Some(versions)
}

/// Whether `method` adds a global scope (`Model::addGlobalScope()`, `addGlobalScopes()`).
fn adds_scope(method: &str) -> bool {
    method.eq_ignore_ascii_case("addGlobalScope") || method.eq_ignore_ascii_case("addGlobalScopes")
}

/// The calls in `body` that add a global scope: the class each names (resolved, so `self` and
/// `static` are the class whose method makes it; `parent` as written; `None` when a variable or
/// an object gives it), and the method.
fn scope_calls(body: &[php::Stmt]) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::StaticCall { class, method, .. } if adds_scope(method) => {
                out.push((
                    Some(class.trim_start_matches('\\').to_owned()),
                    method.clone(),
                ));
            }
            Expr::VarStaticCall { method, .. } | Expr::MethodCall { method, .. }
                if adds_scope(method) =>
            {
                out.push((None, method.clone()));
            }
            _ => {}
        });
    }
    out
}

/// Whether `body` calls `->tenant()` on an object (a panel builder's chain); a call only in a
/// comment isn't one.
fn calls_tenant(body: &[php::Stmt]) -> bool {
    let mut found = false;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::MethodCall { method, .. } = e
                && method.eq_ignore_ascii_case("tenant")
            {
                found = true;
            }
        });
    }
    found
}

/// A version's numbers (`v3.10.1` -> 3, 10, 1); `None` when it isn't only numbers.
fn version_numbers(version: &str) -> Option<Vec<u64>> {
    let numbers: Option<Vec<u64>> = version
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| {
            if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
                p.parse().ok()
            } else {
                None
            }
        })
        .collect();
    numbers.filter(|n| !n.is_empty())
}

/// Whether `version` is inside a `MODEL_CLASSES` range: `any`, `supported` (`SUPPORTED_LARAVEL`),
/// `>=a <b` or `>=a <=b`. `None`: the version or the range doesn't parse.
pub(crate) fn in_range(range: &str, version: &str) -> Option<bool> {
    let range = match range {
        "any" => return Some(true),
        "supported" => SUPPORTED_LARAVEL,
        range => range,
    };
    let v = version_numbers(version)?;
    let mut inside = true;
    let mut bounds = 0;
    for bound in range.split_whitespace() {
        let (op, at) = [">=", "<=", "<"]
            .iter()
            .find_map(|op| bound.strip_prefix(op).map(|at| (*op, at)))?;
        let at = version_numbers(at)?;
        let len = v.len().max(at.len());
        let pad = |x: &[u64]| {
            let mut x = x.to_vec();
            x.resize(len, 0);
            x
        };
        let order = pad(&v).cmp(&pad(&at));
        inside &= match op {
            ">=" => order.is_ge(),
            "<=" => order.is_le(),
            _ => order.is_lt(),
        };
        bounds += 1;
    }
    (bounds > 0).then_some(inside)
}

/// Why the app's version of `package` is unverified for `name`. `None` if in range.
fn package_unchecked(
    sites: &ScopeSites,
    name: &str,
    package: &str,
    range: &str,
    through: &str,
) -> Option<String> {
    let Some(versions) = &sites.versions else {
        return Some(format!("`{name}` of {package}{through}: {NO_LOCK}"));
    };
    let Some(version) = versions.get(package) else {
        return Some(format!(
            "`{name}` of {package}{through}: no installed or locked version of {package} to verify"
        ));
    };
    match in_range(range, version) {
        Some(true) => None,
        Some(false) => Some(format!(
            "`{name}` of {package} {version}{through}: outside the checked range `{range}`"
        )),
        None => Some(format!(
            "`{name}` of {package} `{version}`{through}: not a version to check against `{range}`"
        )),
    }
}

/// The `runtime_scope` row: what Filament's panel tenancy adds to its resources' queries.
fn runtime_scope() -> &'static str {
    MODEL_CLASSES
        .iter()
        .find(|r| r.3 == "runtime_scope")
        .map_or("", |r| r.0)
}

/// Why PHP keeps the model `class` for a global scope that may filter its queries, which the
/// generator doesn't model. Its chain is the class, its parents and every trait of those,
/// transitively. An app class of it (its source found) adds one with an `addGlobalScope()` call
/// in a method or a `#[ScopedBy]`. A package class takes its `MODEL_CLASSES` row: its scope must
/// be free and its package's version inside the row's range (installed or locked; for
/// laravel/framework, php-facts' `generator.laravel` against `SUPPORTED_LARAVEL`); the walk takes
/// its traits from the row and stops at a base row. A class with neither source nor row keeps the
/// model. Outside the chain (`ScopeSites`), so do an `addGlobalScope()` on the class or an app
/// parent of it, one on a class the call doesn't name, and Filament's panel tenancy over a
/// resource of it. `None`: nothing reaches it.
///
/// `soft`: the generated queries of the model leave out its soft-deleted rows themselves.
fn global_scope(facts: &Facts, sites: &ScopeSites, class: &str, soft: bool) -> Option<String> {
    let class = class.trim_start_matches('\\');
    let mut hits: Vec<String> = Vec::new();
    // (class, the app class it is reached through when that isn't the model)
    let mut queue: std::collections::VecDeque<(String, Option<String>)> =
        std::collections::VecDeque::from([(class.to_owned(), None)]);
    let mut seen = BTreeSet::new();
    while let Some((name, via)) = queue.pop_front() {
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let through = via
            .as_ref()
            .map(|v| format!(" (through `{v}`)"))
            .unwrap_or_default();
        if let Some((_, file)) = facts.class(&name)
            && let Some(c) = file.class(&name)
        {
            for m in &c.methods {
                for (_, method) in scope_calls(&m.body) {
                    hits.push(format!("`{method}()` in `{name}`"));
                }
            }
            if c.attributes
                .iter()
                .any(|a| a.name.trim_start_matches('\\') == SCOPED_BY)
            {
                hits.push(format!("`#[ScopedBy]` on `{name}`"));
            }
            let next = (name != class).then(|| name.clone());
            for parent in c.extends.iter().chain(&c.traits) {
                queue.push_back((parent.trim_start_matches('\\').to_owned(), next.clone()));
            }
            continue;
        }
        let Some(&(_, package, range, role, _, scope, traits)) = class_row(&name) else {
            hits.push(format!(
                "`{name}`{through}: its source isn't in the app, and no checked package class matches it"
            ));
            continue;
        };
        match scope {
            "free" | "scoped-by" => {}
            _ if soft && soft_deletes(&name) => {}
            "deny-only" => {
                hits.push(format!("`{name}`{through} scopes queries at run time"));
                continue;
            }
            scope => {
                hits.push(format!("`{name}`{through} adds `{scope}`"));
                continue;
            }
        }
        let unchecked = if package == "laravel/framework" {
            sites.laravel.clone()
        } else {
            package_unchecked(sites, &name, package, range, &through)
        };
        if let Some(why) = unchecked {
            hits.push(why);
            continue;
        }
        if role == "base" {
            continue;
        }
        for t in traits.split(',').filter(|t| !t.is_empty()) {
            queue.push_back((t.to_owned(), via.clone()));
        }
    }
    let mut targets = vec![class.to_owned()];
    targets.extend(
        facts
            .ancestors(class)
            .into_iter()
            .filter(|a| facts.class(a).is_some()),
    );
    for call in &sites.calls {
        if call
            .within
            .as_ref()
            .is_some_and(|w| seen.contains(&w.to_ascii_lowercase()))
        {
            continue;
        }
        match &call.class {
            Some(named) if targets.iter().any(|t| t.eq_ignore_ascii_case(named)) => {
                hits.push(format!("`{named}::{}()` in {}", call.method, call.file));
            }
            Some(_) => {}
            None => hits.push(format!(
                "`{}()` in {} on a class the call doesn't name",
                call.method, call.file
            )),
        }
    }
    if let Some(panel) = &sites.panel {
        let concern = runtime_scope();
        let provider = &panel.provider;
        match &panel.models {
            Err(why) => hits.push(format!(
                "Filament's panel tenancy (`->tenant()` in {provider}) scopes its resources' queries (`{concern}`), and {why}"
            )),
            Ok(models) => {
                if let Some(resource) = models.get(class) {
                    hits.push(format!(
                        "Filament's panel tenancy (`->tenant()` in {provider}) scopes the queries of `{resource}` (`{concern}`)"
                    ));
                }
            }
        }
    }
    let mut unique = BTreeSet::new();
    hits.retain(|h| unique.insert(h.clone()));
    (!hits.is_empty()).then(|| {
        format!(
            "a global scope may filter its queries, which the generator doesn't model: {}",
            hits.join("; ")
        )
    })
}

/// The table a `#[Table(..)]` names when that is all it sets: one literal string argument,
/// positional or `name:`.
fn table_named(args: &[php::Arg]) -> Option<&str> {
    match args {
        [a] if !a.spread && matches!(a.name.as_deref(), None | Some("name")) => match &a.value {
            Expr::Str(s) => Some(s.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// The cast the model gives `column` and whether model:show confirmed it, or why the model leaves
/// the column out. A column model:show lists takes model:show's cast, unless model:show gives
/// none and the model's own source declares one: then neither side is trusted. A column
/// model:show didn't list (a table it couldn't read, a tenant's) takes the cast the model's cast
/// set gives it (`cast_set`), or none, and the visibility the model's literal `$hidden` and
/// `$visible` give it (`visibility_set`). `field_type` then models the cast exactly on the
/// column's type, or the model leaves the column out, never keeping its bare column type.
fn column_cast(
    table: &str,
    column: &Column,
    attr: Option<&crate::facts::PhpAttribute>,
    source: Option<&php::File>,
    class: &str,
    set: &Result<BTreeMap<String, String>, String>,
) -> Result<(Option<String>, bool), CastLeftOut> {
    let at = format!("`{table}.{}`", column.name);
    if let Some(a) = attr {
        if a.cast.is_none()
            && let Some(own) = source.and_then(|f| declared_cast(f, class, &column.name, true))
        {
            return Err(CastLeftOut {
                construct: LISTED_WITHOUT_CAST,
                evidence: format!(
                    "model:show lists {at} without a cast, the model's source declares `{own}`; the field is left out"
                ),
                why: format!(
                    "model:show lists it without a cast, the model's source declares `{own}`"
                ),
            });
        }
        return Ok((a.cast.clone(), true));
    }
    let set = set.as_ref().map_err(|reasons| CastLeftOut {
        construct: CAST_SET_NOT_PROVABLE,
        evidence: format!(
            "{at}: model:show didn't list it and the model's cast set isn't provable ({reasons}), so its cast is unknown, and its {VISIBILITY_NOT_PROVABLE} either; the field is left out"
        ),
        why: format!("{CAST_SET_NOT_PROVABLE}: {reasons}"),
    })?;
    Ok((set.get(&column.name).cloned(), false))
}

/// The casts model:show would report for `class`, when its source proves them. It extends a
/// `cast_base` directly and uses only `cast_trait`s (full names); `casts()` returns a literal
/// array and `$casts` is one (string keys, string or `Foo::class` values, no spread); no method
/// calls `mergeCasts()` or writes `$this->casts`, none of `CAST_METHODS` is overridden, and
/// `$primaryKey`, `$keyType`, `$incrementing`, `$timestamps`, `CREATED_AT`, `UPDATED_AT` and
/// `DELETED_AT` are literals where declared. The set is then Laravel 13's: the incrementing key's
/// `$keyType` (`HasAttributes::getCasts`), `datetime` for the timestamps when they are on
/// (`getDates()`, which model:show reports as `datetime`: `ModelInspector::getCastsWithDates`),
/// `$casts`, then `casts()` (`initializeHasAttributes`), each overriding the ones before, and
/// with `SoftDeletes` `datetime` for `DELETED_AT` unless a cast is declared for it
/// (`initializeSoftDeletes`). `Err`: why the set isn't provable.
pub(crate) fn cast_set(file: &php::File, class: &str) -> Result<BTreeMap<String, String>, String> {
    let Some(c) = file.class(class) else {
        return Err("no source for the model".to_owned());
    };
    let mut why: Vec<String> = Vec::new();
    let parent = c.extends.as_deref().map(|e| e.trim_start_matches('\\'));
    let pivot = parent == Some(PIVOT);
    match parent {
        Some(p) if cast_base(p) => {}
        Some(p) => why.push(format!("parent `{p}`")),
        None => why.push("no parent class".to_owned()),
    }
    let traits: Vec<&str> = c
        .traits
        .iter()
        .map(|t| t.trim_start_matches('\\'))
        .collect();
    for t in &traits {
        if !cast_trait(t) {
            why.push(format!("trait `{t}`"));
        }
    }
    for m in &c.methods {
        if CAST_METHODS.iter().any(|n| n.eq_ignore_ascii_case(&m.name)) {
            why.push(format!("`{}()` overridden", m.name));
        }
    }
    let mut merges = false;
    for m in &c.methods {
        for s in &m.body {
            php::visit_stmt(s, &mut |e| match e {
                Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. }
                    if method.eq_ignore_ascii_case("mergeCasts") =>
                {
                    merges = true;
                }
                Expr::Assign { target, .. } if writes_casts(target) => merges = true,
                _ => {}
            });
        }
    }
    if merges {
        why.push("mergeCasts".to_owned());
    }
    why.extend(model_attributes(c).why);
    let mut own: Vec<(String, String)> = Vec::new();
    if let Some(p) = c
        .properties
        .iter()
        .find(|p| p.name == "casts" && !p.is_static)
    {
        match p.default.as_ref().and_then(literal_casts) {
            Some(items) => own.extend(items),
            None => why.push("computed `$casts`".to_owned()),
        }
    }
    if let Some(m) = c.method("casts") {
        match m.body.as_slice() {
            [php::Stmt::Return(_, Some(e))] if literal_casts(e).is_some() => {
                own.extend(literal_casts(e).unwrap_or_default());
            }
            _ => why.push("computed casts()".to_owned()),
        }
    }
    // A property's (`$name`) or a constant's literal value, when declared.
    let mut literal = |name: &str, ok: fn(&Expr) -> bool| -> Option<Expr> {
        let (label, found) = declared(c, name)?;
        if ok(&found) {
            Some(found)
        } else {
            why.push(format!("`{label}` isn't a literal"));
            None
        }
    };
    let text = |e: &Expr| matches!(e, Expr::Str(_));
    let text_or_null = |e: &Expr| matches!(e, Expr::Str(_) | Expr::Null);
    let flag = |e: &Expr| matches!(e, Expr::Bool(_));
    let as_text = |e: Option<Expr>, default: Option<&str>| match e {
        Some(Expr::Str(s)) => Some(s),
        Some(_) => None,
        None => default.map(str::to_owned),
    };
    let as_flag = |e: Option<Expr>, default: bool| match e {
        Some(Expr::Bool(b)) => b,
        _ => default,
    };
    let key = as_text(literal("primaryKey", text), Some("id"));
    let key_type = as_text(literal("keyType", text), Some("int"));
    let incrementing = as_flag(literal("incrementing", flag), !pivot);
    let timestamps = as_flag(literal("timestamps", flag), true);
    let created = as_text(literal("CREATED_AT", text_or_null), Some("created_at"));
    let updated = as_text(literal("UPDATED_AT", text_or_null), Some("updated_at"));
    let deleted = as_text(literal("DELETED_AT", text_or_null), Some("deleted_at"));
    if !why.is_empty() {
        return Err(why.join("; "));
    }
    let mut set = BTreeMap::new();
    if incrementing && let (Some(key), Some(key_type)) = (key, key_type) {
        set.insert(key, key_type);
    }
    if timestamps {
        for column in [created, updated].into_iter().flatten() {
            set.insert(column, "datetime".to_owned());
        }
    }
    set.extend(own);
    if traits.iter().copied().any(soft_deletes)
        && let Some(column) = deleted
    {
        set.entry(column).or_insert_with(|| "datetime".to_owned());
    }
    Ok(set)
}

/// The property `$name` or the constant `name` a class declares: how it is written, and its value
/// (null for a property without one).
pub(crate) fn declared(c: &php::Class, name: &str) -> Option<(String, Expr)> {
    c.properties
        .iter()
        .find(|p| p.name == name && !p.is_static)
        .map(|p| (format!("${name}"), p.default.clone().unwrap_or(Expr::Null)))
        .or_else(|| {
            c.constants
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, e)| (name.to_owned(), e.clone()))
        })
}

/// `$this->casts` or an item of it, as an assignment's target.
fn writes_casts(e: &Expr) -> bool {
    writes_prop(e, "casts")
}

/// `$this-><prop>` or an item of it, as an assignment's target.
fn writes_prop(e: &Expr, prop: &str) -> bool {
    match e {
        Expr::Prop { object, name, .. } => php::is_this(object) && name == prop,
        Expr::Index(inner, _) => writes_prop(inner, prop),
        _ => false,
    }
}

/// What a model's own source proves about which columns its JSON shows, for those model:show
/// didn't list: its literal `$hidden` and `$visible` (empty where not declared, as Eloquent's).
pub(crate) struct Shown {
    hidden: Vec<String>,
    visible: Vec<String>,
}

impl Shown {
    /// Whether PHP's JSON leaves `column` out (`HasAttributes::getArrayableItems()`: only the
    /// `$visible` columns when it names any, and never a `$hidden` one).
    pub(crate) fn hides(&self, column: &str) -> bool {
        (!self.visible.is_empty() && !self.visible.iter().any(|v| v == column))
            || self.hidden.iter().any(|h| h == column)
    }
}

/// Eloquent's `HidesAttributes` methods, which read or set a model's visibility: a model that
/// overrides one may show any column in its JSON, which then answers 501 wherever a handler
/// builds it (`T::json_extras`).
pub(crate) const VISIBILITY_METHODS: &[&str] = &[
    "getHidden",
    "getVisible",
    "setHidden",
    "setVisible",
    "mergeHidden",
    "mergeVisible",
    "makeHidden",
    "makeVisible",
    "makeHiddenIf",
    "makeVisibleIf",
];

/// The visibility `class`'s own source proves (`Shown`): `$hidden` and `$visible` are literal
/// arrays of strings where declared, and no method writes `$this->hidden` or `$this->visible`
/// but an override of one of `VISIBILITY_METHODS`, whose model's JSON answers 501 anyway. A class
/// whose cast set is provable (`cast_set`) has no parent or trait of the app's, so its own source
/// is all there is. `Err`: why the visibility isn't provable.
pub(crate) fn visibility_set(file: &php::File, class: &str) -> Result<Shown, String> {
    let Some(c) = file.class(class) else {
        return Err("no source for the model".to_owned());
    };
    let mut why: Vec<String> = Vec::new();
    let mut list = |name: &str| -> Vec<String> {
        let Some(p) = c.properties.iter().find(|p| p.name == name && !p.is_static) else {
            return Vec::new();
        };
        let items = match &p.default {
            Some(Expr::Array(items)) => items
                .iter()
                .map(|i| match (i.spread, &i.key, &i.value) {
                    (false, None, Expr::Str(v)) => Some(v.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<String>>>(),
            _ => None,
        };
        items.unwrap_or_else(|| {
            why.push(format!("`${name}` isn't a literal array of names"));
            Vec::new()
        })
    };
    let mut hidden = list("hidden");
    let mut visible = list("visible");
    let attributes = model_attributes(c);
    hidden.extend(attributes.hidden);
    visible.extend(attributes.visible);
    why.extend(attributes.why);
    for m in &c.methods {
        if VISIBILITY_METHODS
            .iter()
            .any(|v| v.eq_ignore_ascii_case(&m.name))
        {
            continue;
        }
        let mut written: Option<&str> = None;
        for s in &m.body {
            php::visit_stmt(s, &mut |e| {
                if let Expr::Assign { target, .. } = e {
                    for prop in ["hidden", "visible"] {
                        if written.is_none() && writes_prop(target, prop) {
                            written = Some(prop);
                        }
                    }
                }
            });
        }
        if let Some(prop) = written {
            why.push(format!("`{}()` writes `$this->{prop}`", m.name));
        }
    }
    if why.is_empty() {
        Ok(Shown { hidden, visible })
    } else {
        Err(why.join("; "))
    }
}

/// A literal casts array's items: string keys, string or `Foo::class` values, no spread.
fn literal_casts(e: &Expr) -> Option<Vec<(String, String)>> {
    let Expr::Array(items) = e else {
        return None;
    };
    items
        .iter()
        .map(|i| match (i.spread, &i.key, &i.value) {
            (false, Some(Expr::Str(k)), Expr::Str(v) | Expr::ClassName(v)) => {
                Some((k.clone(), v.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Eloquent's JSON cast classes, by full name. Their attribute is an object, null for a stored
/// scalar, which the generator doesn't model.
const JSON_CAST_CLASSES: &[&str] = &[
    "Illuminate\\Database\\Eloquent\\Casts\\AsArrayObject",
    "Illuminate\\Database\\Eloquent\\Casts\\AsCollection",
];

/// Eloquent's security cast classes (`secure_cast`), by full name.
const SECURE_CAST_CLASSES: &[&str] = &[
    "Illuminate\\Database\\Eloquent\\Casts\\AsEncryptedArrayObject",
    "Illuminate\\Database\\Eloquent\\Casts\\AsEncryptedCollection",
];

/// The gap of a column whose cast model:show confirmed and the generator doesn't model exactly
/// on the column's type.
pub(crate) const CAST_NOT_EXACT: &str = "cast not modelled on the column's type";

/// The field type of a `base` column (of type `ty`) with the cast `cast`, where the generator
/// models the cast exactly on that type. One rule, whether model:show confirmed the cast or only
/// the model's source gives it: an integer cast on an integer column; `string` on text or `uuid`;
/// `boolean` on `boolean` (on SQLite and MySQL, an integer column); a float cast on a float column, and on
/// a numeric one only as model:show confirmed it (`confirmed`: an `f64`, as the float rule has
/// it); `datetime` and `immutable_datetime` on a timestamp, `date` and `immutable_date` on a date
/// (on SQLite, text); `decimal:N` on a numeric column of scale N; `array` and `json` on a
/// JSON column (on SQLite, text); on text `hashed` (a
/// `PasswordHash`) and the security casts (`encrypted`, `encrypted:*`, `AsEncrypted*`), which
/// the security guards translate or answer 501 for; an accessor's column keeps its type.
/// `Some(None)`: a cast it doesn't model on that type (`object`, `collection`, `AsArrayObject`,
/// `AsCollection`, `json:unicode`, `timestamp`, `datetime:Y-m-d`, a date cast on the other date type, ...). `None`: a class cast (an enum, a
/// custom cast), which `field_type` decides.
fn cast_on(
    driver: Driver,
    base: &FieldType,
    ty: &str,
    cast: &str,
    confirmed: bool,
) -> Option<Option<FieldType>> {
    use FieldType as F;
    let sqlite = driver == Driver::Sqlite;
    let json = || match base {
        F::Json => Some(F::Json),
        F::Text if sqlite => Some(F::Json),
        _ => None,
    };
    let text = |t: F| (*base == F::Text).then_some(t);
    let lower = cast.to_ascii_lowercase();
    Some(match lower.as_str() {
        // Of a JSON column, whether the accessor takes the text or a decoded value isn't known.
        "accessor" | "attribute" => (*base != F::Json).then(|| base.clone()),
        "int" | "integer" => matches!(base, F::I16 | F::I32 | F::I64).then(|| base.clone()),
        "string" => matches!(base, F::Text | F::Uuid).then(|| base.clone()),
        "bool" | "boolean" => match base {
            F::Bool => Some(F::Bool),
            F::I16 | F::I32 | F::I64 if driver != Driver::Postgres => Some(F::Bool),
            _ => None,
        },
        "float" | "double" | "real" => match base {
            F::F64 | F::F32 => Some(F::F64),
            F::Decimal if confirmed => Some(F::F64),
            _ => None,
        },
        "datetime" | "immutable_datetime" => match base {
            F::Timestamp => Some(F::Timestamp),
            F::Text if sqlite => Some(F::Timestamp),
            _ => None,
        },
        "date" | "immutable_date" => match base {
            F::Date => Some(F::Date),
            F::Text if sqlite => Some(F::Date),
            _ => None,
        },
        c if c.starts_with("decimal:") => (*base == F::Decimal
            && numeric_scale(ty).is_some_and(|s| c["decimal:".len()..].parse() == Ok(s)))
        .then_some(F::Decimal),
        "array" | "json" => json(),
        "hashed" => text(F::PasswordHash),
        "encrypted" => text(F::Text),
        c if c.starts_with("encrypted:") => text(F::Text),
        _ if cast.contains('\\') => {
            let class = cast.trim_start_matches('\\');
            if JSON_CAST_CLASSES
                .iter()
                .any(|c| c.eq_ignore_ascii_case(class))
            {
                None
            } else if SECURE_CAST_CLASSES
                .iter()
                .any(|c| c.eq_ignore_ascii_case(class))
            {
                text(F::Text)
            } else {
                return None;
            }
        }
        _ => None,
    })
}

/// Whether the generator models a cast only the model's source gives exactly on `column`'s
/// type (`cast_on`), a class cast never.
#[cfg(test)]
fn exact_cast(driver: Driver, column: &Column, cast: &str) -> bool {
    let ty = column.ty.as_str();
    if column.user_defined || ty.ends_with("[]") {
        return false;
    }
    let base = match driver {
        Driver::Postgres => pg_type(ty),
        Driver::MySql => crate::mysql::field_type(ty),
        Driver::Sqlite => sqlite_type(ty),
    };
    base.is_some_and(|b| cast_on(driver, &b, ty, cast, false).flatten().is_some())
}

/// The scale of a `numeric(p,s)` column type.
fn numeric_scale(ty: &str) -> Option<u32> {
    let args = ty.split_once('(')?.1.split_once(')')?.0;
    args.split_once(',')?.1.trim().parse().ok()
}

/// The Rust field that holds a column (relation key arguments name fields, not columns).
/// Why the model leaves out `column`, when it does (`ir::Model::left_out`): a relation keyed on it
/// isn't modelled, since the generated model hasn't got the field the relation names.
fn left_out_key<'a>(p: &'a Pending, column: &str) -> Option<&'a str> {
    p.model
        .left_out
        .iter()
        .find(|(c, _)| c == column)
        .map(|(_, why)| why.as_str())
}

fn field_of(model: &ir::Model, column: &str) -> String {
    model
        .fields
        .iter()
        .find(|f| f.column.as_deref() == Some(column) || (f.column.is_none() && f.name == column))
        .map(|f| f.name.clone())
        .unwrap_or_else(|| column.to_owned())
}

/// `return $this->belongsTo(User::class, 'author_id')->withDefault();` -> the relation call.
struct RelationCall {
    /// The method called on `$this`.
    method: String,
    args: Vec<php::Arg>,
    chain: Vec<String>,
    /// The arguments of each chained call, in `chain`'s order.
    chain_args: Vec<Vec<Expr>>,
}

fn relation_call(method: &php::FunctionLike) -> Option<RelationCall> {
    let returned = method.body.iter().rev().find_map(|s| match s {
        php::Stmt::Return(_, Some(e)) => Some(e),
        _ => None,
    })?;
    let mut chain = Vec::new();
    let mut chain_args = Vec::new();
    let mut e = returned;
    loop {
        match e {
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                if php::is_this(object) {
                    chain.reverse();
                    chain_args.reverse();
                    return Some(RelationCall {
                        method: method.clone(),
                        args: args.clone(),
                        chain,
                        chain_args,
                    });
                }
                chain.push(method.clone());
                let read = |a: &php::Arg| {
                    if a.plain() {
                        a.value.clone()
                    } else {
                        php::NAMED.clone()
                    }
                };
                chain_args.push(args.iter().map(read).collect());
                e = object;
            }
            _ => return None,
        }
    }
}

/// The join table a `belongsToMany()` call reads and writes: `withPivot()`, `withTimestamps()`
/// (`BelongsToMany.php`; the same on Laravel 12 and 13) and `as()`. `keys`: the key columns of the
/// model and of the related one.
fn join_table(
    call: &RelationCall,
    table: &Table,
    own: &str,
    related: &str,
    driver: Driver,
    keys: [&str; 2],
) -> ir::Pivot {
    let mut p = ir::Pivot {
        table: table.name.clone(),
        own: own.to_owned(),
        related: related.to_owned(),
        own_key: keys[0].to_owned(),
        related_key: keys[1].to_owned(),
        columns: Vec::new(),
        created: None,
        updated: None,
        accessor: "pivot".to_owned(),
        unread: None,
    };
    let mut stamps = ["created_at".to_owned(), "updated_at".to_owned()];
    for (method, args) in call.chain.iter().zip(&call.chain_args) {
        let read = match (method.as_str(), args.as_slice()) {
            ("as", [Expr::Str(name)]) => {
                p.accessor.clone_from(name);
                true
            }
            ("withPivot", args) => {
                let given: Vec<&Expr> = match args {
                    [Expr::Array(items)] => items.iter().map(|i| &i.value).collect(),
                    many => many.iter().collect(),
                };
                let names: Vec<String> = given
                    .iter()
                    .filter_map(|e| e.as_str().map(str::to_owned))
                    .collect();
                let read = names.len() == given.len();
                p.columns.extend(names);
                read
            }
            ("withTimestamps", args) if args.len() <= 2 => (0..2).all(|i| match args.get(i) {
                None | Some(Expr::Null) => {
                    p.columns.push(stamps[i].clone());
                    true
                }
                Some(Expr::Str(name)) => {
                    stamps[i].clone_from(name);
                    p.columns.push(name.clone());
                    true
                }
                Some(Expr::Bool(false)) => true,
                Some(_) => false,
            }),
            _ => false,
        };
        if !read {
            p.unread = Some(format!("`->{method}()` isn't read"));
        }
    }
    let mut seen = BTreeSet::from([own.to_owned(), related.to_owned()]);
    p.columns.retain(|c| seen.insert(c.clone()));
    let [created, updated] = stamps;
    p.created = p.columns.contains(&created).then_some(created);
    p.updated = p.columns.contains(&updated).then_some(updated);
    let ty = |name: &str| {
        let column = table.columns.iter().find(|c| c.name == name)?;
        match driver {
            // Written as text with no zone; `timestamptz` reads it in the session's.
            Driver::Postgres if column.ty.contains("with time zone") => None,
            Driver::Postgres => pg_type(&column.ty),
            Driver::MySql => crate::mysql::field_type(&column.ty),
            Driver::Sqlite => sqlite_type(&column.ty),
        }
    };
    for (column, want) in [(Some(own), FieldType::I64), (Some(related), FieldType::I64)]
        .into_iter()
        .chain([&p.created, &p.updated].map(|c| (c.as_deref(), FieldType::Timestamp)))
    {
        if let Some(column) = column
            && ty(column) != Some(want.clone())
        {
            p.unread
                .get_or_insert_with(|| format!("the type of `{}.{column}`", table.name));
        }
    }
    p
}

/// The app's morph map (`Relation::morphMap([...])` and friends) from its providers.
fn morph_map(facts: &Facts) -> Vec<(String, String)> {
    let mut files = facts.php_files_in("app/Providers");
    files.push("bootstrap/app.php".to_owned());
    let mut out = Vec::new();
    for f in files {
        let Some(file) = facts.parse(&f) else {
            continue;
        };
        let mut visit = |e: &Expr| {
            if let Expr::StaticCall {
                class,
                method,
                args,
            } = e
                && class.ends_with("Relations\\Relation")
                && matches!(
                    method.as_str(),
                    "morphMap" | "enforceMorphMap" | "requireMorphMap"
                )
                && let Some(Expr::Array(items)) = args.first().map(|a| &a.value)
            {
                for item in items {
                    let class = match &item.value {
                        Expr::ClassName(c) => Some(c.clone()),
                        Expr::Str(s) => Some(s.trim_start_matches('\\').to_owned()),
                        _ => None,
                    };
                    if let (Some(Expr::Str(alias)), Some(class)) = (&item.key, class) {
                        out.push((alias.clone(), class));
                    }
                }
            }
        };
        for s in &file.statements {
            php::visit_stmt(s, &mut visit);
        }
        for c in &file.classes {
            for m in &c.methods {
                for s in &m.body {
                    php::visit_stmt(s, &mut visit);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A cast whose write Eloquent transforms for security.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SecureCast {
    /// `encrypted`: `Crypt::encryptString()` on write, `decryptString()` on read.
    Encrypted,
    /// `hashed`: `Hash::make()` on write, unless the value is a hash already.
    Hashed,
    /// `encrypted:array|json|object|collection`, AsEncryptedArrayObject, AsEncryptedCollection:
    /// not modelled yet, so every read and write of the column fails closed.
    NotModelled,
}

/// The security cast `cast` is, if it is one (`encrypted:array`, a cast class's name, with or
/// without its namespace and its `:` arguments).
pub(crate) fn secure_cast(cast: &str) -> Option<SecureCast> {
    let (head, arg) = match cast.split_once(':') {
        Some((h, a)) => (h, Some(a)),
        None => (cast, None),
    };
    let base = head
        .rsplit('\\')
        .next()
        .unwrap_or(head)
        .to_ascii_lowercase();
    match (base.as_str(), arg) {
        ("encrypted", None) => Some(SecureCast::Encrypted),
        ("hashed", None) => Some(SecureCast::Hashed),
        ("encrypted", Some(_)) | ("asencryptedarrayobject", _) | ("asencryptedcollection", _) => {
            Some(SecureCast::NotModelled)
        }
        _ => None,
    }
}

/// How a report names a cast: `encrypted:array`, `AsEncryptedCollection`.
pub(crate) fn cast_label(cast: &str) -> String {
    let (head, arg) = match cast.split_once(':') {
        Some((h, a)) => (h, Some(a)),
        None => (cast, None),
    };
    let base = head.rsplit('\\').next().unwrap_or(head);
    match arg {
        Some(a) if base.eq_ignore_ascii_case("encrypted") => format!("`{base}:{a}`"),
        _ => format!("`{base}`"),
    }
}

/// The accessor or mutator `class`'s own source declares for `column`, named as model:show
/// names it: `get<Column>Attribute()` or `set<Column>Attribute()` (`accessor`), or a method named
/// after the column that returns `Attribute` (`attribute`). PHP matches method names without
/// regard to case.
pub(crate) fn source_accessor(file: &php::File, class: &str, column: &str) -> Option<&'static str> {
    let c = file.class(class)?;
    let studly = names::pascal(column);
    if c.method(&format!("get{studly}Attribute")).is_some()
        || c.method(&format!("set{studly}Attribute")).is_some()
    {
        return Some("accessor");
    }
    c.methods
        .iter()
        .any(|m| {
            !m.is_static
                && m.name.eq_ignore_ascii_case(&studly)
                && m.returns.as_deref().is_some_and(|r| {
                    let r = r.trim_start_matches('\\');
                    r == "Attribute" || r == "Illuminate\\Database\\Eloquent\\Casts\\Attribute"
                })
        })
        .then_some("attribute")
}

/// The classes model `class` is built from whose source is the app's: the class, its parents and
/// its traits, the framework's aside, each as (the file, relative to the app, and the class). A
/// class outside the app's source ends that branch.
pub(crate) fn source_chain(facts: &Facts, class: &str) -> SourceChain {
    app_classes(facts, class).0
}

/// A model's classes as [`source_chain`] gives them: (the file, relative to the app, the class,
/// the parsed file).
pub(crate) type SourceChain = Vec<(String, String, std::rc::Rc<php::File>)>;

/// The walk [`source_chain`] and [`app_lineage`] share: the classes model `class` is built from
/// whose source is the app's (the class, its parents and its traits, the framework's aside), each
/// as (the file, relative to the app, the class, the parsed file), and the first class on the way
/// whose source isn't the app's, which ends that branch.
fn app_classes(facts: &Facts, class: &str) -> (SourceChain, Option<String>) {
    app_classes_for_query(facts, class, &[])
}

fn app_classes_for_query(
    facts: &Facts,
    class: &str,
    allow: &[&str],
) -> (SourceChain, Option<String>) {
    let mut out = Vec::new();
    let mut outside = None;
    let mut todo = vec![class.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(c) = todo.pop() {
        let c = c.trim_start_matches('\\').to_owned();
        if !seen.insert(c.clone()) || c.starts_with("Illuminate\\") || allow.contains(&c.as_str()) {
            continue;
        }
        let Some((rel, file)) = facts.class(&c) else {
            if outside.is_none() {
                outside = Some(c);
            }
            continue;
        };
        if let Some(k) = file.class(&c) {
            todo.extend(k.extends.iter().cloned());
            todo.extend(k.traits.iter().cloned());
        }
        out.push((rel, c, file));
    }
    (out, outside)
}

/// Whether a model's JSON leaves out the relation loaded under `name`, as it does a column
/// (`HasAttributes::getArrayableItems()`, which `relationsToArray()` calls too; the join table's
/// row is such a relation, `pivot` or the name `as()` gives). model:show doesn't say so: it lists
/// a relation whether or not `$hidden` names it. A list that isn't literal counts as hiding.
pub(crate) fn hides_relation(facts: &Facts, class: &str, name: &str) -> bool {
    let (chain, _) = app_classes(facts, class);
    chain
        .iter()
        .any(|(_, c, file)| visibility_set(file, c).map_or(true, |s| s.hides(name)))
}

/// Why the relations and accessors in the JSON of model `class` may have the names of their methods
/// (`$snakeAttributes` that isn't true): the class, a parent or a trait declares it, or the app
/// sets it for every model.
pub(crate) fn own_json_names(facts: &Facts, class: &str) -> Option<String> {
    for (rel, class, file) in source_chain(facts, class) {
        let declared = file
            .class(&class)
            .and_then(|k| k.property("snakeAttributes"));
        if let Some(declared) = declared {
            let kept = declared.default != Some(Expr::Bool(true));
            return kept.then(|| format!("{rel}:{} declares it", declared.line));
        }
    }
    facts.own_json_names().map(str::to_owned)
}

/// The attributes PHP appends to model `php`'s JSON (`$appends`): those model:show reports
/// appended; when it reported no attributes for the model, those the `$appends` property of its
/// source declares (the class's, else a parent's or a trait's: the first in [`source_chain`]
/// order that declares one), then those the first class's `#[Appends]` names. An `#[Appends]`
/// whose names aren't literals adds none here: it makes the model's cast set not provable
/// (`model_attributes`), so a model model:show listed nothing for keeps no column.
pub(crate) fn appended(facts: &Facts, php: &PhpModel) -> Vec<String> {
    if !php.attributes.is_empty() {
        return php
            .attributes
            .iter()
            .filter(|a| a.appended)
            .map(|a| a.name.clone())
            .collect();
    }
    let appends = format!("{ELOQUENT_ATTRIBUTES}Appends");
    let mut declared: Option<Vec<String>> = None;
    let mut attribute: Option<Vec<String>> = None;
    for (_, class, file) in source_chain(facts, &php.class) {
        let Some(k) = file.class(&class) else {
            continue;
        };
        if declared.is_none()
            && let Some(prop) = k
                .properties
                .iter()
                .find(|p| p.name == "appends" && !p.is_static)
        {
            declared = Some(match &prop.default {
                Some(Expr::Array(items)) => items
                    .iter()
                    .filter_map(|i| match &i.value {
                        Expr::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            });
        }
        // `#[Appends]`: the first class up the parent chain that carries one
        // (`Model::resolveClassAttribute()`), merged after `$appends` (`mergeAppends()`).
        if attribute.is_none()
            && k.kind == php::ClassKind::Class
            && k.attributes.iter().any(|a| a.name == appends)
        {
            attribute = Some(model_attributes(k).appends);
        }
    }
    let mut out = declared.unwrap_or_default();
    for name in attribute.unwrap_or_default() {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The cast `class`'s source declares for `column`: in the array its `casts()` method returns,
/// else in its `$casts` property. A string value; with `classes`, a `Foo::class` value too, as
/// the class's name.
pub(crate) fn declared_cast(
    file: &php::File,
    class: &str,
    column: &str,
    classes: bool,
) -> Option<String> {
    let c = file.class(class)?;
    let from_items = |items: &[php::ArrayItem]| -> Option<String> {
        items.iter().find_map(|i| match (&i.key, &i.value) {
            (Some(Expr::Str(k)), Expr::Str(v)) if k == column => Some(v.clone()),
            (Some(Expr::Str(k)), Expr::ClassName(v)) if classes && k == column => Some(v.clone()),
            _ => None,
        })
    };
    if let Some(m) = c.method("casts")
        && let Some(php::Stmt::Return(_, Some(Expr::Array(items)))) = m.body.last()
        && let Some(v) = from_items(items)
    {
        return Some(v);
    }
    c.properties
        .iter()
        .find(|p| p.name == "casts")
        .and_then(|p| match &p.default {
            Some(Expr::Array(items)) => from_items(items),
            _ => None,
        })
}

/// The field a column holds: `Ok((None, None))` where the generator doesn't map the column's
/// type, `Ok((Some(type), note))` where it models the column's cast, if any, exactly on that type
/// (`cast_on`; a string-backed enum model:show confirmed, on text, is a Rust enum), with a note for
/// an `encrypted*` cast,
/// and `Err(why)` where it doesn't: the model then leaves the column out, never keeping it as its
/// bare column type. `confirmed`: model:show listed the cast.
fn field_type(
    driver: Driver,
    column: &Column,
    cast: Option<&str>,
    confirmed: bool,
    facts: &Facts,
    enums: &mut BTreeMap<String, ir::EnumType>,
    enum_names: &mut BTreeSet<String>,
) -> Result<(Option<FieldType>, Option<String>), String> {
    let ty = column.ty.as_str();
    let base = if column.user_defined || ty.ends_with("[]") {
        None
    } else {
        match driver {
            Driver::Postgres => pg_type(ty),
            Driver::MySql => crate::mysql::field_type(ty),
            Driver::Sqlite => sqlite_type(ty),
        }
    };
    let Some(base) = base else {
        return Ok((None, None));
    };
    let Some(cast) = cast else {
        // PHP's attribute of a JSON column without a cast is the column's text.
        return Ok(match base {
            FieldType::Json => (Some(FieldType::Text), None),
            base => (Some(base), None),
        });
    };
    let not_exact = |what: &str| {
        let unconfirmed = if confirmed {
            ""
        } else {
            ", which model:show didn't confirm,"
        };
        format!("its cast `{cast}`{what}{unconfirmed} isn't modelled exactly on a `{ty}` column")
    };
    if let Some(on) = cast_on(driver, &base, ty, cast, confirmed) {
        let Some(field) = on else {
            return Err(not_exact(""));
        };
        let note = cast.to_ascii_lowercase().starts_with("encrypted").then(|| {
            format!(
                "`{}` has PHP's `{cast}` cast: PHP serializes the decrypted value; the generator keeps the stored text and leaves the field out of JSON (decrypting isn't generated yet)",
                column.name
            )
        });
        return Ok((Some(field), note));
    }
    // A class: a PHP backed enum model:show confirmed becomes a Rust enum on a text column.
    if let Some((_, file)) = facts.class(cast)
        && let Some(class) = file.class(cast)
        && class.kind == php::ClassKind::Enum
    {
        if !confirmed {
            return Err(not_exact(
                " (an enum that can be generated only when `model:show` confirms its cast)",
            ));
        }
        if class.backing.as_deref() == Some("string") && base == FieldType::Text {
            let name = enums.get(cast).map(|e| e.name.clone()).unwrap_or_else(|| {
                names::unique(names::type_name(names::basename(cast)), enum_names)
            });
            let variants: Vec<(String, String)> = class
                .cases
                .iter()
                .filter_map(|(n, v)| {
                    v.as_ref()
                        .and_then(|v| v.as_str())
                        .map(|v| (names::type_name(n), v.to_owned()))
                })
                .collect();
            if variants.len() == class.cases.len() && !variants.is_empty() {
                enums.entry(cast.to_owned()).or_insert(ir::EnumType {
                    name: name.clone(),
                    php_class: cast.to_owned(),
                    module: "enums".to_owned(),
                    variants,
                });
                return Ok((Some(FieldType::Enum(name)), None));
            }
        }
        return Err(not_exact(&format!(
            " ({} backing, conversion requires a string-backed enum on a text column and a value for every case)",
            class.backing.as_deref().unwrap_or("pure")
        )));
    }
    Err(not_exact(" (a custom cast)"))
}

/// `config('app.timezone')` is the literal `'UTC'` (`config/app.php`), not read from the
/// environment: the zone the generated app runs in is UTC wherever it is deployed.
fn fixed_utc(facts: &Facts) -> bool {
    let zone = crate::lang::app_setting(facts, "timezone", "APP_TIMEZONE", "UTC", &mut Vec::new());
    zone.env.is_none() && zone.default.eq_ignore_ascii_case("UTC")
}

/// A PostgreSQL `timestamp[(n)] with time zone` column, as `format_type()` names it.
fn with_time_zone(ty: &str) -> bool {
    ty.starts_with("timestamp") && ty.ends_with(" with time zone")
}

/// A time or date column the generated model can't hold as PHP does ([`ir::UncastTime`]), or
/// `None` for one PHP holds as a date. model:show's cast decides: it reports `getDates()`'
/// timestamps as `datetime` casts. A `datetime` or `immutable_datetime` cast (a format after `:`
/// too) is a date, and on a `date` column a `date` or `immutable_date` one; no cast is a column
/// without one; any other cast (`timestamp`, `date` on a time column, `accessor` for a mutator, a
/// class) leaves its status unknown to the generator. The model's own `$dateFormat` (its class,
/// or a parent or trait inside the app) leaves it unknown too: PHP writes and reads its dates in
/// that format. So do, for a column without a date cast, a set mutator for it (PHP runs it
/// instead of keeping the value as given) and a class the model is built from outside the app
/// (which may declare either).
///
/// A column model:show didn't report (no attributes for the model, or the column missing from
/// those it reported) takes the class's own literal cast ([`declared_cast`]), and the timestamps
/// Eloquent's `getDates()` adds (`created_at` and `updated_at` unless `$timestamps` is false or
/// the class renames them, `deleted_at` with `SoftDeletes`), only when nothing else can change
/// it: every class the model is built from is the app's own or the framework's ([`app_lineage`],
/// the proof the JSON's hidden columns take), none of them has a set mutator for the column, its
/// own `$dateFormat` or a `mergeCasts()` call, and its `casts()` is a literal array. Otherwise
/// the status is unknown, naming why. The column's type is never the source's: every field's
/// type is the migrated database's (the schema read, `format_type()` on PostgreSQL), and a
/// `timestamp with time zone` column is left out before this rule unless the app's zone is a
/// fixed UTC literal.
#[allow(clippy::too_many_arguments)]
fn uncast_time(
    driver: Driver,
    ty: &FieldType,
    sql_type: &str,
    column: &str,
    cast: Option<&str>,
    source_cast: Option<&str>,
    reported: bool,
    facts: &Facts,
    class: &str,
) -> Option<ir::UncastTime> {
    let date_column = *ty == FieldType::Date;
    let dated = |c: &str| {
        let c = c.to_ascii_lowercase();
        let head = c.split(':').next().unwrap_or_default().to_owned();
        matches!(head.as_str(), "datetime" | "immutable_datetime")
            || (date_column && matches!(head.as_str(), "date" | "immutable_date"))
    };
    let lineage = app_lineage(facts, class);
    // A class built from one outside the app: its own source is still read.
    let alone = lineage.is_err().then(|| facts.class(class)).flatten();
    let own: Vec<&php::Class> = match (&lineage, &alone) {
        (Ok(l), _) => l
            .iter()
            .filter_map(|(name, _, file)| file.class(name))
            .collect(),
        (Err(_), Some((_, file))) => file.class(class).into_iter().collect(),
        (Err(_), None) => Vec::new(),
    };
    let format = own.iter().find_map(|c| date_format(c));
    let unknown = match (cast, source_cast) {
        _ if format.is_some() => format,
        (Some(c), _) if dated(c) => return None,
        (Some(c), _) if c == "accessor" || c == "attribute" => {
            Some("the model has an accessor or mutator for it".to_owned())
        }
        (Some(c), _) => Some(format!("its cast `{c}` isn't a `datetime` cast")),
        (None, Some(c)) if reported => Some(format!(
            "its cast `{c}` is declared in the model's source only"
        )),
        (None, None) if reported => None,
        (None, own_cast) => match unreported_why(facts, class, &lineage, &own, column) {
            Some(why) => Some(why),
            None => match own_cast {
                Some(c) if dated(c) => return None,
                Some(c) => Some(format!("its cast `{c}` isn't a `datetime` cast")),
                None if stamp(&own, column) => return None,
                None => Some(
                    "model:show didn't report the column and its own casts declare none (a cast its traits or parents declare doesn't count)"
                        .to_owned(),
                ),
            },
        },
    };
    // A class outside the app may set a mutator or a date format for it.
    let unknown = unknown
        .or_else(|| {
            lineage.as_ref().err().map(|outside| {
                format!("`{outside}`, which `{class}` is built from, isn't the app's own source")
            })
        })
        .or_else(|| own.iter().find_map(|c| set_mutator(c, column)));
    let ty = sql_type.trim().to_ascii_lowercase();
    let proven = !date_column
        && match driver {
            Driver::MySql => false,
            Driver::Sqlite => ty == "datetime",
            Driver::Postgres => ty == "timestamp(0) without time zone",
        };
    Some(ir::UncastTime {
        sql_type: sql_type.to_owned(),
        unknown,
        proven,
        driver,
        date: date_column,
    })
}

/// Why the own literal cast of a column model:show didn't report doesn't settle its status, or
/// `None`: a class the model is built from outside the app, a set mutator, `mergeCasts()`, a
/// `casts()` that computes its array.
fn unreported_why(
    facts: &Facts,
    class: &str,
    lineage: &Result<Lineage, String>,
    own: &[&php::Class],
    column: &str,
) -> Option<String> {
    let lineage = match lineage {
        Ok(l) => l,
        Err(outside) => {
            return Some(format!(
                "model:show didn't report the column, and `{outside}`, which `{class}` is built from, isn't the app's own source"
            ));
        }
    };
    if let Some(why) = own.iter().find_map(|c| set_mutator(c, column)) {
        return Some(why);
    }
    for (name, rel, _) in lineage {
        let text = std::fs::read_to_string(facts.app_dir.join(rel)).unwrap_or_default();
        if text.is_empty() || text.contains("mergeCasts") {
            return Some(format!(
                "model:show didn't report the column, and `{name}` merges casts at run time (`mergeCasts()`) or its source isn't readable"
            ));
        }
    }
    if let Some(c) = own.first()
        && let Some(m) = c.method("casts")
        && !matches!(
            m.body.as_slice(),
            [php::Stmt::Return(_, Some(Expr::Array(_)))]
        )
    {
        return Some(format!(
            "model:show didn't report the column, and `{class}::casts()` computes its array"
        ));
    }
    None
}

/// A model's classes as [`app_lineage`] gives them.
pub(crate) type Lineage = Vec<(String, String, std::rc::Rc<php::File>)>;

/// The classes a model is built from inside the app: the class, its parents and traits, the
/// framework's (`Illuminate\`) aside, as (class, the file's path relative to the app, the parsed
/// file); `Err` names the first one whose source isn't the app's. Nothing outside the app shapes
/// the model when this is `Ok` (`T::visibility_changes` uses the same proof).
pub(crate) fn app_lineage(facts: &Facts, class: &str) -> Result<Lineage, String> {
    let (chain, outside) = app_classes(facts, class);
    if let Some(outside) = outside {
        return Err(outside);
    }
    Ok(chain
        .into_iter()
        .map(|(rel, c, file)| (c, rel, file))
        .collect())
}

/// The model's own date format, named: a `$dateFormat` property or a `getDateFormat()` method.
fn date_format(c: &php::Class) -> Option<String> {
    if c.properties.iter().any(|p| p.name == "dateFormat") {
        return Some(format!("`{}` sets its own `$dateFormat`", c.fqn));
    }
    c.method("getDateFormat")
        .map(|_| format!("`{}` has its own `getDateFormat()`", c.fqn))
}

/// A timestamp Eloquent's `getDates()` adds as a date, for the classes the model is built from
/// inside the app (`own`, the model's first): `created_at` and `updated_at` unless one of them
/// sets `$timestamps` to false or renames the column (`CREATED_AT`, `UPDATED_AT`), `deleted_at`
/// when one uses `SoftDeletes`.
fn stamp(own: &[&php::Class], column: &str) -> bool {
    if own.is_empty() {
        return false;
    }
    match column {
        "created_at" | "updated_at" => {
            let renamed = if column == "created_at" {
                "CREATED_AT"
            } else {
                "UPDATED_AT"
            };
            !own.iter().any(|c| {
                c.properties
                    .iter()
                    .any(|p| p.name == "timestamps" && matches!(p.default, Some(Expr::Bool(false))))
                    || c.constants.iter().any(|(n, _)| n == renamed)
            })
        }
        "deleted_at" => own
            .iter()
            .any(|c| c.traits.iter().any(|t| t.ends_with("\\SoftDeletes"))),
        _ => false,
    }
}

/// The set mutator the class declares for `column`, named: `set<Column>Attribute()`, or an
/// `Attribute` method (`<column>()` returning `Attribute`).
fn set_mutator(c: &php::Class, column: &str) -> Option<String> {
    let studly = names::pascal(column);
    let setter = format!("set{studly}Attribute");
    if c.method(&setter).is_some() {
        return Some(format!("`{}` sets it through `{setter}()`", c.fqn));
    }
    c.method(&studly)
        .filter(|m| {
            m.returns
                .as_deref()
                .is_some_and(|r| r.rsplit('\\').next() == Some("Attribute"))
        })
        .map(|m| format!("`{}::{}()` is an `Attribute`", c.fqn, m.name))
}

fn pg_type(ty: &str) -> Option<FieldType> {
    let head = ty.split('(').next().unwrap_or(ty).trim();
    Some(match head {
        "bigint" | "int8" | "bigserial" => FieldType::I64,
        "integer" | "int" | "int4" | "serial" => FieldType::I32,
        "smallint" | "int2" | "smallserial" => FieldType::I16,
        "boolean" | "bool" => FieldType::Bool,
        "real" | "float4" => FieldType::F32,
        "double precision" | "float8" => FieldType::F64,
        "numeric" | "decimal" => FieldType::Decimal,
        "character varying" | "varchar" | "text" | "character" | "char" | "bpchar" | "citext"
        | "name" => FieldType::Text,
        "uuid" => FieldType::Uuid,
        "json" | "jsonb" => FieldType::Json,
        "date" => FieldType::Date,
        "bytea" => FieldType::Bytes,
        "inet" => FieldType::IpAddr,
        _ if head.starts_with("timestamp") => FieldType::Timestamp,
        _ if head.starts_with("time") => FieldType::Time,
        _ => return None,
    })
}

fn sqlite_type(ty: &str) -> Option<FieldType> {
    let head = ty.split('(').next().unwrap_or(ty).trim();
    Some(match head {
        // SQLite stores tinyint(1) as an integer. Only a model cast makes it a boolean.
        name if name.eq_ignore_ascii_case("tinyint") => FieldType::I64,
        "boolean" | "bool" => FieldType::Bool,
        "integer" | "int" | "bigint" | "smallint" | "mediumint" => FieldType::I64,
        "varchar" | "text" | "char" | "clob" | "string" | "nvarchar" | "character varying" => {
            FieldType::Text
        }
        "numeric" | "decimal" => FieldType::Decimal,
        "float" | "double" | "real" | "double precision" => FieldType::F64,
        "datetime" | "timestamp" => FieldType::Timestamp,
        "date" => FieldType::Date,
        "time" => FieldType::Time,
        "blob" => FieldType::Bytes,
        _ => return None,
    })
}

/// The model config/auth.php's `users` provider names: `App\Models\User` unless the file
/// says otherwise (`env('AUTH_MODEL', App\Models\User::class)` keeps the default).
pub(crate) fn auth_model(facts: &Facts) -> String {
    let default = "App\\Models\\User".to_owned();
    let Some(file) = facts.parse("config/auth.php") else {
        return default;
    };
    let mut found = None;
    for st in &file.statements {
        crate::php::visit_stmt(st, &mut |e| {
            if let crate::php::Expr::Array(items) = e {
                for i in items {
                    if matches!(&i.key, Some(crate::php::Expr::Str(k)) if k == "model") {
                        let class = match &i.value {
                            crate::php::Expr::ClassName(c) => Some(c.clone()),
                            crate::php::Expr::Call(n, args) if n == "env" => {
                                match crate::php::Expr::positional(args, 1) {
                                    Some(crate::php::Expr::ClassName(c)) => Some(c.clone()),
                                    _ => None,
                                }
                            }
                            _ => None,
                        };
                        if found.is_none() {
                            found = class;
                        }
                    }
                }
            }
        });
    }
    found.unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, ty: &str, user_defined: bool) -> Column {
        Column {
            name: name.to_owned(),
            ty: ty.to_owned(),
            nullable: name != "id",
            default: None,
            auto_increment: name == "id",
            generated: false,
            user_defined,
        }
    }

    #[test]
    fn sqlite_tinyint_values_stay_integers_without_a_boolean_cast() {
        let (_dir, facts) = app(None);
        let column = column("active", "tinyint(1)", false);
        for (cast, want) in [
            (None, FieldType::I64),
            (Some("integer"), FieldType::I64),
            (Some("bool"), FieldType::Bool),
            (Some("boolean"), FieldType::Bool),
        ] {
            for confirmed in [false, true] {
                let (ty, _) = field_type(
                    Driver::Sqlite,
                    &column,
                    cast,
                    confirmed,
                    &facts,
                    &mut BTreeMap::new(),
                    &mut BTreeSet::new(),
                )
                .unwrap();
                assert_eq!(ty.as_ref(), Some(&want), "{cast:?} confirmed={confirmed}");
            }
        }
        assert_eq!(pg_type("boolean"), Some(FieldType::Bool));
        assert_eq!(sqlite_type("boolean"), Some(FieldType::Bool));
    }

    /// An app with one model on `tides` (its source a plain Eloquent model, the Laravel version
    /// php-facts records a supported one, as collector output has it), and `config/app.php`
    /// holding `timezone` as given (no file when `None`: Laravel's default,
    /// `env('APP_TIMEZONE', 'UTC')`).
    fn app(timezone: Option<&str>) -> (tempfile::TempDir, Facts) {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        std::fs::write(
            app.join("php-facts.json"),
            r#"{"schema": "cognate.php-facts/1", "generator": {"laravel": "13.45.0"}, "laravel": {"routes": [], "providers": [], "events": {"events": {}, "wildcards": []}, "models": [{"class": "App\\Models\\Tide", "raw": {"table": "tides", "events": [], "observers": [], "attributes": [{"name": "id", "cast": "int"}, {"name": "noted_at", "cast": "datetime"}, {"name": "logged_at", "cast": "datetime"}, {"name": "seen_at", "cast": "datetime"}]}}]}}"#,
        )
        .unwrap();
        std::fs::write(
            app.join("composer.json"),
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(app.join("app/Models")).unwrap();
        std::fs::write(
            app.join("app/Models/Tide.php"),
            "<?php\n\nnamespace App\\Models;\n\nuse Illuminate\\Database\\Eloquent\\Model;\n\nclass Tide extends Model\n{\n}\n",
        )
        .unwrap();
        if let Some(tz) = timezone {
            std::fs::create_dir_all(app.join("config")).unwrap();
            std::fs::write(
                app.join("config/app.php"),
                format!("<?php\n\nreturn [\n    'name' => 'Tides',\n    'timezone' => {tz},\n];\n"),
            )
            .unwrap();
        }
        let facts = Facts::load(app, &app.join("php-facts.json"), None).expect("facts");
        (dir, facts)
    }

    #[test]
    fn fallback_scan_names_missing_models_without_inventing_model_facts() {
        let (dir, _) = app(None);
        let root = dir.path();
        std::fs::write(
            root.join("app/Order.php"),
            "<?php\nnamespace App;\nuse Illuminate\\Database\\Eloquent\\Model as Record;\nabstract class BaseOrder extends Record {}\nclass Order extends BaseOrder {}\nclass Tool extends Other {}\n",
        )
        .unwrap();
        let path = root.join("php-facts.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let vendor = root.join("app/vendor");
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::write(
            vendor.join("Other.php"),
            "<?php namespace Other; class Hidden extends \\Illuminate\\Database\\Eloquent\\Model {}",
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&vendor, root.join("app/Linked")).unwrap();
        for mode in ["phpstan", "scan"] {
            json["stages"]["model:show"]["model_source"] = serde_json::json!(mode);
            std::fs::write(&path, json.to_string()).unwrap();
            let facts = Facts::load(root, &path, None).unwrap();
            let units = missing_model_units(&facts);
            if mode == "phpstan" {
                assert!(units.is_empty());
                continue;
            }
            assert_eq!(units.len(), 1);
            assert_eq!(units[0].id, "model:App\\Order");
            assert_eq!(units[0].source.as_deref(), Some("app/Order.php:5"));
            assert!(units[0].reasons[0].contains("App\\Order"));
            assert_eq!(facts.models.len(), 1);
        }
    }

    #[test]
    fn query_only_tables_require_standard_eloquent_dispatch() {
        let (dir, _) = app(None);
        let root = dir.path();
        for (name, body) in [
            (
                "Plain",
                "class Plain extends Tide { public function label() {} }",
            ),
            (
                "Total",
                "class Total extends Tide { public static function CoUnT() { return 17; } }",
            ),
            ("Derived", "class Derived extends Total {}"),
            (
                "Checks",
                "trait Checks { public static function exists() {} }",
            ),
            ("Checked", "class Checked extends Tide { use Checks; }"),
            (
                "Scoped",
                "class Scoped extends Tide { public function scopeCount($q) {} }",
            ),
            (
                "Rooted",
                "class Rooted extends Tide { public static function query() {} }",
            ),
            (
                "Filtered",
                "class Filtered extends Tide { public static function where() {} }",
            ),
            (
                "Custom",
                "class Custom extends Tide { public function newEloquentBuilder($q) {} }",
            ),
            (
                "Boot",
                "class Boot extends Tide { protected static function booted() {} }",
            ),
            (
                "Builder",
                "class Builder extends Tide { protected static $builder = Other::class; }",
            ),
            (
                "Magic",
                "class Magic extends Tide { public static function __callStatic($m, $a) {} }",
            ),
        ] {
            std::fs::write(
                root.join(format!("app/Models/{name}.php")),
                format!("<?php\n\nnamespace App\\Models;\n\n{body}\n"),
            )
            .unwrap();
        }
        let facts = Facts::load(root, &root.join("php-facts.json"), None).unwrap();
        assert!(standard_aggregate_query(&facts, r"App\Models\Plain"));
        for name in [
            "Total", "Derived", "Checked", "Scoped", "Rooted", "Filtered", "Custom", "Boot",
            "Builder", "Magic",
        ] {
            let class = format!(r"App\Models\{name}");
            assert!(app_lineage(&facts, &class).is_ok(), "{name}");
            assert!(!standard_aggregate_query(&facts, &class), "{name}");
        }
    }

    #[test]
    fn boot_methods_that_only_register_write_events_leave_queries_alone() {
        let (dir, _) = app(None);
        let root = dir.path();
        for (name, body, standard) in [
            (
                "Coded",
                "trait Coded { public static function bootCoded(): void { static::creating(function ($m) { $m->code = 'a'; }); } }",
                None,
            ),
            (
                "Seen",
                "trait Seen { public static function bootSeen(): void { static::retrieved(fn ($m) => $m); } }",
                None,
            ),
            (
                "Narrow",
                "trait Narrow { public static function bootNarrow(): void { static::creating(fn ($m) => $m); static::addGlobalScope('a', fn ($q) => $q); } }",
                None,
            ),
            (
                "Filled",
                "trait Filled { public function initializeFilled(): void { $this->code = 'a'; } }",
                None,
            ),
            ("Pass", "class Pass extends Tide { use Coded; }", Some(true)),
            (
                "Slip",
                "class Slip extends Tide { protected static function booted(): void { static::saving(fn ($m) => $m); } }",
                Some(true),
            ),
            ("Look", "class Look extends Tide { use Seen; }", Some(false)),
            (
                "Part",
                "class Part extends Tide { use Narrow; }",
                Some(false),
            ),
            (
                "Full",
                "class Full extends Tide { use Filled; }",
                Some(false),
            ),
            (
                "Own",
                "class Own extends Tide { protected static function boot(): void { static::saving(fn ($m) => $m); } }",
                Some(false),
            ),
        ] {
            std::fs::write(
                root.join(format!("app/Models/{name}.php")),
                format!("<?php\n\nnamespace App\\Models;\n\n{body}\n"),
            )
            .unwrap();
            let Some(standard) = standard else { continue };
            let facts = Facts::load(root, &root.join("php-facts.json"), None).unwrap();
            let class = format!(r"App\Models\{name}");
            let lineage = app_lineage(&facts, &class).unwrap();
            assert_eq!(
                standard_query_hooks(&lineage, true, false),
                standard,
                "{name}"
            );
        }
    }

    #[test]
    fn numeric_affinity_is_a_rust_only_model_guard() {
        let (_dir, mut facts) = app(None);
        let attr = facts.models[0]
            .attributes
            .iter_mut()
            .find(|a| a.name == "noted_at")
            .unwrap();
        attr.cast = Some("float".to_owned());
        attr.hidden = true;
        for (driver, name) in [(Driver::Postgres, "pgsql"), (Driver::Sqlite, "sqlite")] {
            for ty in ["numeric", "decimal(8,2)", "double precision"] {
                let schema = DbSchema {
                    schema: "cognate.db-schema/1".to_owned(),
                    driver: name.to_owned(),
                    schemas: Vec::new(),
                    tables: vec![Table {
                        mysql_collation: None,
                        schema: None,
                        name: "tides".to_owned(),
                        columns: vec![
                            column("id", "integer", false),
                            column("noted_at", ty, false),
                        ],
                        primary_key: vec!["id".to_owned()],
                        indexes: Vec::new(),
                        foreign_keys: Vec::new(),
                    }],
                    views: Vec::new(),
                };
                let rust = analyze_rust(&facts, &schema, driver);
                if ty == "double precision" {
                    assert_eq!(rust.models.len(), 1);
                } else {
                    assert!(rust.models.is_empty(), "{name} {ty}");
                    assert!(rust.structs.is_empty());
                    assert_eq!(rust.query_only.len(), 1);
                    let table = &rust.query_only[0];
                    assert!(table.relations.is_empty());
                    assert!(!table.authenticatable);
                    assert_eq!(table.fields.len(), 1);
                    assert_eq!(table.fields[0].name, "id");
                    let why = &rust.kept[r"App\Models\Tide"];
                    assert!(why.contains("tides.noted_at"), "{why}");
                    assert!(why.contains("the numeric column needs PHP's (float) of its text"));
                }
                let shared = analyze(&facts, &schema, driver);
                assert!(shared.query_only.is_empty());
                assert!(shared.kept.is_empty());
                assert!(
                    shared.models[0]
                        .fields
                        .iter()
                        .any(|f| { f.name == "noted_at" && f.ty == FieldType::F64 })
                );
            }
        }
    }

    /// A PostgreSQL `timestamp with time zone` column, its type as the migrated database names it
    /// (`format_type()`), maps to the time type only in an app whose `config('app.timezone')` is a
    /// fixed `'UTC'` literal: PHP stores the app zone's wall clock in it and reads it back with the
    /// session's offset, which no translated read keeps yet. Anywhere else it is left out, the
    /// model's gap naming the column type and the zone; a `timestamp without time zone` column
    /// maps in every app, and a domain over either (a user-defined type) is left out as before.
    #[test]
    fn a_timestamp_with_time_zone_maps_only_in_a_fixed_utc_app() {
        let schema = DbSchema {
            schema: "cognate.schema/1".to_owned(),
            driver: "pgsql".to_owned(),
            schemas: vec!["public".to_owned()],
            tables: vec![Table {
                mysql_collation: None,
                schema: None,
                name: "tides".to_owned(),
                columns: vec![
                    column("id", "bigint", false),
                    column("noted_at", "timestamp(0) with time zone", false),
                    column("logged_at", "timestamp with time zone", false),
                    column("seen_at", "timestamp(0) without time zone", false),
                    column("kept_at", "tide_moment", true),
                ],
                primary_key: vec!["id".to_owned()],
                indexes: Vec::new(),
                foreign_keys: Vec::new(),
            }],
            views: Vec::new(),
        };
        let cases: &[(Option<&str>, bool)] = &[
            (None, false),
            (Some("env('APP_TIMEZONE', 'UTC')"), false),
            (Some("env('APP_TIMEZONE')"), false),
            (Some("'Europe/Berlin'"), false),
            (Some("'UTC'"), true),
        ];
        for &(timezone, fixed_utc) in cases {
            let (_dir, facts) = app(timezone);
            let out = analyze(&facts, &schema, Driver::Postgres);
            let model = &out.models[0];
            let ty = |name: &str| {
                model
                    .fields
                    .iter()
                    .find(|f| f.name == name)
                    .map(|f| f.ty.clone())
            };
            let unit = out
                .units
                .iter()
                .find(|u| u.id == "model:App\\Models\\Tide")
                .unwrap();
            let gap = |column: &str| {
                unit.gaps
                    .iter()
                    .find(|g| g.evidence.contains(&format!("`tides.{column}`")))
                    .map(|g| g.evidence.clone())
            };
            let case = format!("{timezone:?}");
            assert_eq!(ty("seen_at"), Some(FieldType::Timestamp), "{case}");
            assert_eq!(gap("seen_at"), None, "{case}");
            assert_eq!(ty("kept_at"), None, "{case}");
            assert!(gap("kept_at").is_some(), "{case}");
            for (column, sql) in [
                ("noted_at", "timestamp(0) with time zone"),
                ("logged_at", "timestamp with time zone"),
            ] {
                if fixed_utc {
                    assert_eq!(ty(column), Some(FieldType::Timestamp), "{case} {column}");
                    assert_eq!(gap(column), None, "{case} {column}");
                } else {
                    assert_eq!(ty(column), None, "{case} {column}");
                    let why = gap(column).unwrap_or_else(|| panic!("{case} {column}"));
                    assert!(why.contains(&format!("`{sql}`")), "{case}: {why}");
                    assert!(why.contains("not a fixed UTC literal"), "{case}: {why}");
                }
            }
        }
    }

    /// One walk gives both views of the classes a model is built from. `source_chain` lists the
    /// app's own (an app parent, an app trait; the framework's end a branch); `app_lineage` is the
    /// same list when every class on the way is the app's, and otherwise names the first one that
    /// isn't (a package parent, a package trait; with both, the trait, which the walk takes
    /// first), while `source_chain` still lists the app's classes around it.
    #[test]
    fn source_chain_and_app_lineage_are_one_walk() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        let put = |rel: &str, body: &str| {
            let path = app.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        };
        put(
            "composer.json",
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        );
        put(
            "php-facts.json",
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        );
        put(
            "config/tenancy.php",
            "<?php return ['database' => ['central_connection' => env('DB_CONNECTION', 'central')], 'none' => null, 'empty' => '', 'made' => made(), 'unset' => env('X')];",
        );
        for (name, body) in [
            (
                "Base",
                "class Base extends \\Illuminate\\Database\\Eloquent\\Model {}",
            ),
            ("Stamps", "trait Stamps {}"),
            ("Tide", "class Tide extends Base { use Stamps; }"),
            (
                "Tokens",
                r"class Tokens extends Base { use \Laravel\Sanctum\HasApiTokens; }",
            ),
            (
                "MixedTraits",
                r"class MixedTraits extends Base { use \Pkg\Sluggable, \Laravel\Sanctum\HasApiTokens; }",
            ),
            (
                "Reef",
                "use Pkg\\Model;\n\nclass Reef extends Model { use Stamps; }",
            ),
            (
                "Port",
                "class Port extends \\Stancl\\Tenancy\\Database\\Models\\Tenant { use \\Stancl\\Tenancy\\Database\\Concerns\\HasDatabase; }",
            ),
            (
                "Moved",
                "class Moved extends Port { public function getConnectionName() { return 'other'; } }",
            ),
            (
                "Quay",
                "class Quay extends Base { public function getConnectionName(): ?string { return config('tenancy.database.central_connection'); } }",
            ),
            (
                "Computed",
                "class Computed extends Base { public function getConnectionName() { return $this->x ?? config('tenancy.database.central_connection'); } }",
            ),
            (
                "Shoal",
                "use Pkg\\Sluggable;\n\nclass Shoal extends Base { use Sluggable; }",
            ),
            (
                "Wreck",
                "class Wreck extends \\Pkg\\Model { use \\Pkg\\Sluggable; }",
            ),
        ] {
            put(
                &format!("app/Models/{name}.php"),
                &format!("<?php\n\nnamespace App\\Models;\n\n{body}\n"),
            );
        }
        let facts = Facts::load(app, &app.join("php-facts.json"), None).expect("facts");
        for (model, central, tenant) in [
            ("Port", true, true),
            ("Moved", false, true),
            ("Quay", true, false),
            ("Computed", false, false),
            ("Tokens", false, false),
            ("Tide", false, false),
        ] {
            let class = format!("App\\Models\\{model}");
            assert_eq!(central_model(&facts, &class), central, "{model}");
            assert_eq!(tenant_model(&facts, &class), tenant, "{model}");
        }
        use ConnectionName::{Current, Named, Unsure};
        for (key, name) in [
            (CENTRAL_KEY, Named),
            ("tenancy.made", Unsure),
            ("tenancy.absent", Current),
            ("tenancy.none", Current),
            ("tenancy.empty", Current),
            ("tenancy.unset", Unsure),
        ] {
            assert_eq!(config::connection_name(&facts, key), name, "{key}");
        }
        put("config/tenancy.php", "<?php return [];");
        let bare = Facts::load(app, &app.join("php-facts.json"), None).expect("facts");
        assert_eq!(config::connection_name(&bare, CENTRAL_KEY), Current);
        let port = app_classes_for_query(&facts, r"App\Models\Port", MYSQL_PACKAGES);
        assert_eq!((port.0.len(), port.1), (1, None));
        let tokens = r"App\Models\Tokens";
        assert!(app_lineage(&facts, tokens).is_err());
        assert!(
            app_classes_for_query(&facts, tokens, &[SANCTUM_TOKENS])
                .1
                .is_none()
        );
        assert_eq!(
            app_classes_for_query(&facts, r"App\Models\MixedTraits", &[SANCTUM_TOKENS])
                .1
                .as_deref(),
            Some(r"Pkg\Sluggable")
        );
        let cases: &[(&str, &[&str], Option<&str>)] = &[
            ("Tide", &["Tide", "Stamps", "Base"], None),
            ("Reef", &["Reef", "Stamps"], Some("Pkg\\Model")),
            ("Shoal", &["Shoal", "Base"], Some("Pkg\\Sluggable")),
            ("Wreck", &["Wreck"], Some("Pkg\\Sluggable")),
        ];
        for &(model, chain, outside) in cases {
            let class = format!("App\\Models\\{model}");
            let want: Vec<(String, String)> = chain
                .iter()
                .map(|c| (format!("App\\Models\\{c}"), format!("app/Models/{c}.php")))
                .collect();
            let listed: Vec<(String, String)> = source_chain(&facts, &class)
                .into_iter()
                .map(|(rel, c, _)| (c, rel))
                .collect();
            assert_eq!(listed, want, "{model}: source_chain");
            match (app_lineage(&facts, &class), outside) {
                (Ok(lineage), None) => {
                    let lineage: Vec<(String, String)> =
                        lineage.into_iter().map(|(c, rel, _)| (c, rel)).collect();
                    assert_eq!(lineage, want, "{model}: app_lineage");
                }
                (Err(first), Some(o)) => assert_eq!(first, o, "{model}: app_lineage"),
                (got, _) => panic!("{model}: app_lineage {:?}", got.map(|l| l.len())),
            }
        }
    }

    /// `App\Models\Post`'s cast set from a source whose model body is `body`.
    fn post_casts(head: &str, body: &str) -> Result<BTreeMap<String, String>, String> {
        let src = format!(
            "<?php\n\nnamespace App\\Models;\n\nuse App\\Enums\\Kind;\nuse Illuminate\\Database\\Eloquent\\Model;\nuse Illuminate\\Database\\Eloquent\\SoftDeletes;\n\nclass Post {head}\n{{\n{body}\n}}\n"
        );
        cast_set(&php::parse(src.as_bytes()), "App\\Models\\Post")
    }

    /// A model's source proves its cast set when it extends Eloquent's `Model`, `User` or
    /// `Pivot` and its casts are literals: Eloquent's implicit casts (the incrementing key's
    /// `$keyType`, the timestamps, `SoftDeletes`' column) under the declared ones, `casts()`
    /// over `$casts`. Anything that could add or change a cast the source doesn't show names why.
    #[test]
    fn a_cast_set_is_proved_from_the_source_or_names_why_not() {
        let set = post_casts(
            "extends Model",
            "    use SoftDeletes;\n    public const UPDATED_AT = null;\n    protected $keyType = 'string';\n    protected $casts = ['body' => 'array', 'deleted_at' => 'date'];\n    protected function casts(): array\n    {\n        return ['body' => 'json', 'kind' => Kind::class];\n    }",
        )
        .unwrap();
        let want: BTreeMap<String, String> = [
            ("id", "string"),
            ("created_at", "datetime"),
            ("deleted_at", "date"),
            ("body", "json"),
            ("kind", "App\\Enums\\Kind"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        assert_eq!(set, want);
        let plain = post_casts("extends Model", "    public $timestamps = false;").unwrap();
        assert_eq!(
            plain.into_iter().collect::<Vec<_>>(),
            [("id".to_owned(), "int".to_owned())]
        );
        let pivot = post_casts(
            "extends \\Illuminate\\Database\\Eloquent\\Relations\\Pivot",
            "    public $timestamps = false;",
        )
        .unwrap();
        assert!(pivot.is_empty(), "{pivot:?}");
        for (head, body, why) in [
            ("extends Base", "", "parent `App\\Models\\Base`"),
            (
                "extends Model",
                "    use HasThing;",
                "trait `App\\Models\\HasThing`",
            ),
            (
                "extends Model",
                "    protected static function booted(): void\n    {\n        static::retrieved(fn ($m) => $m->mergeCasts(['a' => 'int']));\n    }",
                "mergeCasts",
            ),
            (
                "extends Model",
                "    public function __construct(array $a = [])\n    {\n        parent::__construct($a);\n        $this->casts['a'] = 'int';\n    }",
                "mergeCasts",
            ),
            (
                "extends Model",
                "    protected function casts(): array\n    {\n        return [...parent::casts(), 'a' => 'int'];\n    }",
                "computed casts()",
            ),
            (
                "extends Model",
                "    protected $primaryKey = self::KEY;",
                "`$primaryKey` isn't a literal",
            ),
            (
                "extends Model",
                "    public function getKeyType()\n    {\n        return 'string';\n    }",
                "`getKeyType()` overridden",
            ),
        ] {
            let got = post_casts(head, body);
            assert!(
                got.as_ref().is_err_and(|e| e.contains(why)),
                "{head} {body}: {got:?}, want {why}"
            );
        }
    }

    /// `App\Models\Post`'s own attributes (`model_attributes`) from a source whose lines before
    /// `class` are `before` and whose model body is `body`.
    fn post_attributes(before: &str, body: &str) -> ModelAttributes {
        let src = format!(
            "<?php\n\nnamespace App\\Models;\n\nuse Illuminate\\Database\\Eloquent\\Attributes\\Appends;\nuse Illuminate\\Database\\Eloquent\\Attributes\\Hidden;\nuse Illuminate\\Database\\Eloquent\\Attributes\\Initialize;\nuse Illuminate\\Database\\Eloquent\\Attributes\\Table;\nuse Illuminate\\Database\\Eloquent\\Attributes\\Visible;\nuse Illuminate\\Database\\Eloquent\\Model;\n\n{before}\nclass Post extends Model\n{{\n{body}\n}}\n"
        );
        let file = php::parse(src.as_bytes());
        model_attributes(file.class("App\\Models\\Post").unwrap())
    }

    /// Default-deny: `#[Hidden]`, `#[Visible]` and `#[Appends]` with literal names are read as
    /// Eloquent merges them; `#[Override]` changes nothing; every other attribute on the class, a
    /// method or a property, an `#[Initialize]` method, a method named `initialize..` and a hooked
    /// property each make the model's cast set and visibility not provable, naming why.
    #[test]
    fn a_models_attributes_are_read_exactly_or_name_why_it_isn_t_provable() {
        let read = post_attributes(
            "#[Hidden(['password', 'token'])]\n#[Visible('id', 'name')]\n#[Appends(['badge'])]",
            "    #[\\Override]\n    protected function casts(): array\n    {\n        return [];\n    }",
        );
        assert!(read.why.is_empty(), "{:?}", read.why);
        assert_eq!(read.hidden, ["password", "token"]);
        assert_eq!(read.visible, ["id", "name"]);
        assert_eq!(read.appends, ["badge"]);
        for (before, body, why) in [
            ("#[Table(keyType: 'string')]", "", "attribute `#[Table]`"),
            (
                "#[Hidden(self::HIDDEN)]",
                "",
                "`#[Hidden]` with arguments that aren't literal names",
            ),
            (
                "#[Hidden(columns: ['a'])]",
                "",
                "`#[Hidden]` with arguments that aren't literal names",
            ),
            ("#[Audited]", "", "attribute `App\\Models\\Audited`"),
            (
                "",
                "    #[Initialize]\n    public function prime(): void {}",
                "`prime()` carries `#[Initialize]`",
            ),
            (
                "",
                "    public function initializeHidesAttributes(): void {}",
                "`initializeHidesAttributes()` overridden",
            ),
            (
                "",
                "    #[Scope]\n    protected function active($q) {}",
                "attribute `App\\Models\\Scope` on `active()`",
            ),
            (
                "",
                "    #[\\Illuminate\\Database\\Eloquent\\Attributes\\Scope]\n    public function active($q) {}",
                "attribute `Illuminate\\Database\\Eloquent\\Attributes\\Scope` on `active()`",
            ),
            (
                "",
                "    #[Marked]\n    protected $guarded = [];",
                "attribute `App\\Models\\Marked` on `$guarded`",
            ),
            (
                "",
                "    protected array $hidden {\n        get => ['a'];\n    }",
                "hooked property `$hidden`",
            ),
        ] {
            let got = post_attributes(before, body);
            assert!(
                got.why.iter().any(|w| w == why),
                "{before} {body}: {:?}, want {why}",
                got.why
            );
        }
        let set = post_casts(
            "extends Model",
            "    #[\\Override]\n    public function getRouteKeyName()\n    {\n        return 'id';\n    }",
        );
        assert!(set.is_ok(), "{set:?}");
        let set = post_casts(
            "extends Model",
            "    #[\\Illuminate\\Database\\Eloquent\\Attributes\\Scope]\n    protected function active($q) {}",
        );
        assert!(set.is_ok(), "{set:?}");
    }

    /// Only the casts the generator models exactly on the column's type are taken from a
    /// model's source: never one it would keep as the bare column type.
    #[test]
    fn an_unconfirmed_cast_is_exact_only_on_its_own_column_type() {
        let cases: &[(&str, &str, bool)] = &[
            ("integer", "bigint", true),
            ("int", "integer", true),
            ("string", "character varying(255)", true),
            ("string", "integer", false),
            ("boolean", "boolean", true),
            ("boolean", "integer", false),
            ("float", "double precision", true),
            ("float", "numeric(8,2)", false),
            ("decimal:2", "numeric(8,2)", true),
            ("decimal:2", "numeric(8,3)", false),
            ("datetime", "timestamp(0) without time zone", true),
            ("datetime", "character varying(255)", false),
            ("date", "date", true),
            ("timestamp", "timestamp(0) without time zone", false),
            ("array", "jsonb", true),
            ("array", "text", false),
            ("json", "json", true),
            ("object", "jsonb", false),
            ("collection", "jsonb", false),
            ("json:unicode", "jsonb", false),
            (
                "Illuminate\\Database\\Eloquent\\Casts\\AsArrayObject",
                "jsonb",
                false,
            ),
            (
                "\\Illuminate\\Database\\Eloquent\\Casts\\AsCollection",
                "json",
                false,
            ),
            ("encrypted", "text", true),
            ("encrypted", "jsonb", false),
            ("hashed", "character varying(255)", true),
            ("encrypted:array", "text", true),
            (
                "Illuminate\\Database\\Eloquent\\Casts\\AsEncryptedCollection",
                "text",
                true,
            ),
            ("App\\Casts\\AsEncryptedCollection", "text", false),
            ("App\\Enums\\Kind", "character varying(255)", false),
        ];
        for &(cast, ty, exact) in cases {
            assert_eq!(
                exact_cast(Driver::Postgres, &column("c", ty, false), cast),
                exact,
                "{cast} on {ty}"
            );
        }
    }
}
