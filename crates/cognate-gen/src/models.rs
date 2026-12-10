//! Models: `#[model]` structs from `model:show` (casts, hidden attributes, relations), the
//! live schema (column types) and the model's source (relation arguments, traits), plus Rust
//! enums for PHP backed-enum casts and morph enums for polymorphic relations.

use std::collections::{BTreeMap, BTreeSet};

use crate::facts::{Facts, PhpModel};
use crate::ir::{self, Driver, FieldType, RelationKind};
use crate::names;
use crate::php::{self, Expr};
use crate::report::{Gap, GapClass, Kind, Status, Unit};
use crate::schema::{Column, DbSchema, Table};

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
    pub enums: Vec<ir::EnumType>,
    pub morphs: Vec<ir::MorphEnum>,
    pub units: Vec<Unit>,
    /// PHP class -> Rust struct, for the generated models.
    pub structs: BTreeMap<String, String>,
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

pub fn analyze(facts: &Facts, schema: &DbSchema, driver: Driver) -> Output {
    let morph_map = morph_map(facts);
    let mut units = Vec::new();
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
        let file = m.file.clone().or_else(|| facts.class_file(&m.class));
        let source = file.as_deref().and_then(|f| facts.parse(f));
        let module = names::ident(&name);
        let morph_name = morph_map
            .iter()
            .find(|(_, class)| *class == m.class)
            .map(|(alias, _)| alias.clone())
            .unwrap_or_else(|| m.class.clone());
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
                attributes_shown: !m.attributes.is_empty(),
            },
            gaps: Vec::new(),
        });
    }

    let structs: BTreeMap<String, String> = pending
        .iter()
        .map(|p| (p.php.class.clone(), p.name.clone()))
        .collect();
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
        let mut field_names = BTreeSet::new();
        for column in &p.table.columns {
            let attr = attrs.get(column.name.as_str()).copied();
            let cast = attr.and_then(|a| a.cast.clone());
            // A column with a PHP accessor or mutator (model:show's cast `accessor` or
            // `attribute`; for a column model:show didn't report, one the model's own source
            // declares): PHP reads or writes its value through code that isn't translated, so
            // the model leaves it out, and a read, a write, or a JSON of the model that shows it
            // fails closed. The key column keeps its field.
            let accessor = match cast.as_deref() {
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
            let zoned = driver == Driver::Postgres
                && !column.user_defined
                && with_time_zone(&column.ty)
                && !fixed_utc;
            let (ty, note) = if zoned {
                (None, None)
            } else {
                field_type(
                    driver,
                    column,
                    cast.as_deref(),
                    facts,
                    &mut enums,
                    &mut enum_names,
                )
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
            let mut hidden = attr.is_some_and(|a| a.hidden);
            let source_cast = if cast.is_none() {
                p.source
                    .as_deref()
                    .and_then(|f| declared_cast(f, &p.model.class, &column.name, true))
            } else {
                None
            };
            // A security cast's column stays out of JSON: PHP serializes the decrypted value,
            // which the model doesn't hold; a `hashed` one (a `PasswordHash`, which laravel-rust
            // never serializes) too. The JSON of a model whose such column PHP serializes fails
            // closed (`T::secure_serialized`). The cast is php-facts', else the one the model's
            // source declares.
            let secure = cast
                .clone()
                .or_else(|| source_cast.clone())
                .and_then(|c| secure_cast(&c));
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
                    cast.as_deref(),
                    source_cast.as_deref(),
                    attr.is_some(),
                    facts,
                    &p.model.class,
                )
            })
            .flatten();
            p.model.fields.push(ir::Field {
                column: (name != column.name).then(|| column.name.clone()),
                ty,
                nullable: column.nullable,
                has_default: !column.auto_increment && column.default.is_some(),
                key: key_column.as_deref() == Some(column.name.as_str()) && column.name != "id",
                hidden,
                doc: None,
                cast,
                source_cast,
                uncast_time,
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
            if class.traits.iter().any(|t| t.ends_with("\\SoftDeletes")) {
                p.model.notes.push(
                    "PHP soft-deletes this model (`SoftDeletes`). Laravel Rust 0.1.4 has the `deleted_at` column but no query-level soft delete: filter `deleted_at` in every query."
                        .to_owned(),
                );
            }
            if class.traits.iter().any(|t| {
                t.contains("Tenancy")
                    || t.contains("BelongsToTenant")
                    || t.contains("CentralConnection")
            }) {
                p.model.notes.push(format!(
                    "Uses tenancy traits ({}): stancl/tenancy has no Laravel Rust counterpart; queries aren't scoped to a tenant.",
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
                "PHP reads it on the `{conn}` connection; the struct uses the default connection."
            ));
        }
    }

    // Relations.
    let by_class: BTreeMap<String, usize> = pending
        .iter()
        .enumerate()
        .map(|(i, p)| (p.php.class.clone(), i))
        .collect();
    // (child index, morph name) -> parents (index)
    let mut morph_groups: BTreeMap<(usize, String), BTreeSet<usize>> = BTreeMap::new();
    let mut relations: Vec<Vec<ir::Relation>> = vec![Vec::new(); pending.len()];
    let mut gaps: Vec<Vec<Gap>> = vec![Vec::new(); pending.len()];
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
            let call = p
                .source
                .as_ref()
                .and_then(|s| s.class(&p.php.class))
                .and_then(|c| c.method(&rel.name))
                .and_then(relation_call);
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
            let field = names::unique(names::ident(&rel.name), &mut rel_names);
            let kind = rel.kind.as_str();
            let str_arg = |n: usize| call.args.get(n).and_then(|a| a.as_str()).map(str::to_owned);
            let has_dynamic_arg = call
                .args
                .iter()
                .skip(1)
                .any(|a| !matches!(a, Expr::Str(_) | Expr::Null));
            if has_dynamic_arg && !matches!(kind, "MorphTo") {
                gaps[i].push(gap(
                    "relation with computed key arguments",
                    format!(
                        "`{}::{}()` passes keys that aren't string literals",
                        names::basename(&p.php.class),
                        rel.name
                    ),
                ));
                continue;
            }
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
                    let mut keys = None;
                    match kind {
                        "BelongsTo" => {
                            let fk = str_arg(1).unwrap_or_else(|| format!("{}_id", names::snake(&rel.name)));
                            let Some(col) = p.table.columns.iter().find(|c| c.name == fk) else {
                                gaps[i].push(gap("relation whose key column isn't in the schema", format!("`{}.{fk}`", p.table.name)));
                                continue;
                            };
                            optional = col.nullable;
                            if fk != format!("{field}_id") {
                                args.push(("foreign_key".to_owned(), field_of(&p.model, &fk)));
                            }
                            if let Some(owner) = str_arg(2).filter(|o| o != "id") {
                                args.push(("owner_key".to_owned(), field_of(&pending[ri].model, &owner)));
                            }
                            keys = Some((fk.clone(), str_arg(2).unwrap_or_else(|| "id".to_owned())));
                        }
                        "HasOne" | "HasMany" => {
                            let fk = str_arg(1).unwrap_or_else(|| format!("{}_id", names::snake(names::basename(&p.php.class))));
                            if !pending[ri].table.columns.iter().any(|c| c.name == fk) {
                                gaps[i].push(gap("relation whose key column isn't in the schema", format!("`{}.{fk}`", pending[ri].table.name)));
                                continue;
                            }
                            if fk != format!("{}_id", names::snake(&p.name)) {
                                args.push(("foreign_key".to_owned(), field_of(&pending[ri].model, &fk)));
                            }
                            if let Some(local) = str_arg(2).filter(|o| o != "id") {
                                args.push(("local_key".to_owned(), field_of(&p.model, &local)));
                            }
                            keys = Some((fk.clone(), str_arg(2).unwrap_or_else(|| "id".to_owned())));
                            optional = true;
                        }
                        _ => {
                            let (a, b) = (names::snake(names::basename(&p.php.class)), names::snake(names::basename(&rel.related)));
                            let mut pair = [a.clone(), b.clone()];
                            pair.sort();
                            let table = str_arg(1).unwrap_or_else(|| pair.join("_"));
                            let fpk = str_arg(2).unwrap_or_else(|| format!("{a}_id"));
                            let rpk = str_arg(3).unwrap_or_else(|| format!("{b}_id"));
                            if schema.table(&table).is_none() {
                                gaps[i].push(gap("relation whose pivot table isn't in the schema", format!("`{table}`")));
                                continue;
                            }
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
                        keys,
                        order: order.clone(),
                    });
                }
                "MorphMany" | "MorphOne" => {
                    let (Some(ri), Some(morph)) = (related, str_arg(1)) else {
                        gaps[i].push(gap("morph relation to a model that wasn't generated", format!("`{}::{}()`", names::basename(&p.php.class), rel.name)));
                        continue;
                    };
                    if call.args.len() > 2 {
                        gaps[i].push(gap("morph relation with custom columns", format!("`{}::{}()`", names::basename(&p.php.class), rel.name)));
                        continue;
                    }
                    morph_groups.entry((ri, morph.clone())).or_default().insert(i);
                    relations[i].push(ir::Relation {
                        kind: if kind == "MorphMany" { RelationKind::MorphMany } else { RelationKind::MorphOne },
                        field,
                        target: pending[ri].name.clone(),
                        optional: kind == "MorphOne",
                        args: Vec::new(),
                        morph_field: Some((pending[ri].name.clone(), names::ident(&morph))),
                        php_name: rel.name.clone(),
                        keys: None,
                        order: Vec::new(),
                    });
                }
                "MorphTo" => {
                    // Built below from the parents that point at it.
                    let name = str_arg(0).unwrap_or_else(|| rel.name.clone());
                    if call.args.len() > 1 {
                        gaps[i].push(gap("morph relation with custom columns", format!("`{}::{}()`", names::basename(&p.php.class), rel.name)));
                        continue;
                    }
                    morph_groups.entry((i, names::snake(&name))).or_default();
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
                    "`{}::{morph}`: no generated model declares a morphMany/morphOne to it, so the parent list (Laravel Rust's #[morph] enum) can't be built",
                    pending[*child].name
                ),
                bridge: None,
            });
            continue;
        }
        let type_col = format!("{morph}_type");
        let id_col = format!("{morph}_id");
        let table = &pending[*child].table;
        let (Some(tc), Some(ic)) = (
            table.columns.iter().find(|c| c.name == type_col),
            table.columns.iter().find(|c| c.name == id_col),
        ) else {
            gaps[*child].push(Gap {
                class: GapClass::NotYet,
                construct: "morph relation whose columns aren't in the schema".to_owned(),
                location: pending[*child].file.clone(),
                evidence: format!("`{}.{type_col}` / `{id_col}`", table.name),
                bridge: None,
            });
            continue;
        };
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
        let optional = tc.nullable || ic.nullable;
        if let Some(f) = pending[*child]
            .model
            .fields
            .iter_mut()
            .find(|f| f.name == names::ident(&type_col))
        {
            f.ty = FieldType::MorphType(enum_name.clone());
        }
        let mut taken: BTreeSet<String> = pending[*child]
            .model
            .fields
            .iter()
            .map(|f| f.name.clone())
            .chain(relations[*child].iter().map(|r| r.field.clone()))
            .collect();
        let field = names::ident(morph);
        if taken.contains(&field) {
            gaps[*child].push(Gap {
                class: GapClass::NotYet,
                construct: "morph-to field name taken".to_owned(),
                location: pending[*child].file.clone(),
                evidence: format!("`{field}` is already a field of `{}`", pending[*child].name),
                bridge: None,
            });
            continue;
        }
        taken.insert(field.clone());
        relations[*child].push(ir::Relation {
            kind: RelationKind::MorphTo,
            field,
            target: enum_name,
            optional,
            args: Vec::new(),
            morph_field: None,
            php_name: morph.clone(),
            keys: None,
            order: Vec::new(),
        });
    }

    let mut models = Vec::new();
    for (i, mut p) in pending.into_iter().enumerate() {
        p.model.relations = std::mem::take(&mut relations[i]);
        p.gaps.extend(std::mem::take(&mut gaps[i]));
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
        // The user model of config/auth.php's provider: Laravel Rust's session guard needs it to
        // derive `Authenticatable` (laravel-rust docs/authentication.md, "Registering the
        // session guard"), with the hashed password and the remember token.
        if p.model.class == auth_model(facts)
            && p.model
                .fields
                .iter()
                .any(|f| f.name == "password" && f.ty == FieldType::PasswordHash && !f.nullable)
        {
            p.model.authenticatable = true;
            for f in &mut p.model.fields {
                if f.name == "remember_token" && f.ty == FieldType::Text {
                    f.ty = FieldType::RememberToken;
                }
            }
        }
        models.push(p.model);
    }
    Output {
        models,
        enums: enums.into_values().collect(),
        morphs,
        units,
        structs,
    }
}

/// The Rust field that holds a column (relation key arguments name fields, not columns).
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
    args: Vec<Expr>,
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
                        args: args.iter().map(|a| a.value.clone()).collect(),
                        chain,
                        chain_args,
                    });
                }
                chain.push(method.clone());
                chain_args.push(args.iter().map(|a| a.value.clone()).collect());
                e = object;
            }
            _ => return None,
        }
    }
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

/// The Rust field type for a column, refined by the PHP cast. The note explains a cast that
/// couldn't be honoured.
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
    let mut out = Vec::new();
    let mut outside = None;
    let mut todo = vec![class.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(c) = todo.pop() {
        let c = c.trim_start_matches('\\').to_owned();
        if !seen.insert(c.clone()) || c.starts_with("Illuminate\\") {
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

/// The attributes PHP appends to model `php`'s JSON (`$appends`): those model:show reports
/// appended; when it reported no attributes for the model, those the `$appends` property of its
/// source declares (the class's, else a parent's or a trait's: the first in [`source_chain`]
/// order that declares one).
pub(crate) fn appended(facts: &Facts, php: &PhpModel) -> Vec<String> {
    if !php.attributes.is_empty() {
        return php
            .attributes
            .iter()
            .filter(|a| a.appended)
            .map(|a| a.name.clone())
            .collect();
    }
    for (_, class, file) in source_chain(facts, &php.class) {
        let Some(k) = file.class(&class) else {
            continue;
        };
        if let Some(prop) = k
            .properties
            .iter()
            .find(|p| p.name == "appends" && !p.is_static)
        {
            return match &prop.default {
                Some(Expr::Array(items)) => items
                    .iter()
                    .filter_map(|i| match &i.value {
                        Expr::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
        }
    }
    Vec::new()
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

fn field_type(
    driver: Driver,
    column: &Column,
    cast: Option<&str>,
    facts: &Facts,
    enums: &mut BTreeMap<String, ir::EnumType>,
    enum_names: &mut BTreeSet<String>,
) -> (Option<FieldType>, Option<String>) {
    let ty = column.ty.as_str();
    let base = if column.user_defined || ty.ends_with("[]") {
        None
    } else {
        match driver {
            Driver::Postgres => pg_type(ty),
            Driver::Sqlite => sqlite_type(ty),
        }
    };
    let Some(base) = base else {
        return (None, None);
    };
    let Some(cast) = cast else {
        return (Some(base), None);
    };
    let lower = cast.to_ascii_lowercase();
    let textual = base == FieldType::Text;
    let sqlite = driver == Driver::Sqlite;
    let keep = |why: String| (Some(base.clone()), Some(why));
    match lower.as_str() {
        "int" | "integer" | "string" => (Some(base), None),
        "bool" | "boolean" => match base {
            FieldType::Bool => (Some(base), None),
            FieldType::I64 | FieldType::I32 | FieldType::I16 if sqlite => {
                (Some(FieldType::Bool), None)
            }
            _ => keep(format!(
                "`{}` is cast to bool in PHP but is a `{ty}` column; kept as its column type",
                column.name
            )),
        },
        "float" | "double" | "real" => match base {
            FieldType::F64 | FieldType::F32 | FieldType::Decimal => (Some(FieldType::F64), None),
            _ => (Some(base), None),
        },
        c if c == "datetime"
            || c == "immutable_datetime"
            || c == "timestamp"
            || c.starts_with("datetime:")
            || c.starts_with("immutable_datetime:") =>
        {
            match base {
                FieldType::Timestamp => (Some(base), None),
                FieldType::Text if sqlite => (Some(FieldType::Timestamp), None),
                FieldType::Date => (Some(FieldType::Date), None),
                _ => keep(format!(
                    "`{}` is a datetime cast on a `{ty}` column; kept as its column type",
                    column.name
                )),
            }
        }
        c if c == "date" || c == "immutable_date" || c.starts_with("date:") => match base {
            FieldType::Date | FieldType::Timestamp => (Some(FieldType::Date), None),
            FieldType::Text if sqlite => (Some(FieldType::Date), None),
            _ => keep(format!(
                "`{}` is a date cast on a `{ty}` column; kept as its column type",
                column.name
            )),
        },
        c if c.starts_with("decimal:") => (Some(FieldType::Decimal), None),
        "array" | "json" | "object" | "collection" => match base {
            FieldType::Json => (Some(base), None),
            FieldType::Text if sqlite => (Some(FieldType::Json), None),
            _ => keep(format!(
                "`{}` is a `{cast}` cast on a `{ty}` column; kept as text",
                column.name
            )),
        },
        "hashed" => (Some(FieldType::PasswordHash), None),
        c if c.starts_with("encrypted") => (
            Some(base),
            Some(format!(
                "`{}` has PHP's `{cast}` cast: PHP serializes the decrypted value; the generator keeps the stored text and leaves the field out of JSON (decrypting isn't generated yet)",
                column.name
            )),
        ),
        "accessor" | "attribute" => (Some(base), None),
        _ if lower.ends_with("asarrayobject")
            || lower.ends_with("ascollection")
            || lower.ends_with("asencryptedarrayobject") =>
        {
            match base {
                FieldType::Json => (Some(base), None),
                FieldType::Text if sqlite => (Some(FieldType::Json), None),
                _ => keep(format!(
                    "`{}` has the `{cast}` cast on a `{ty}` column; kept as its column type",
                    column.name
                )),
            }
        }
        _ => {
            // A class: a PHP backed enum becomes a Rust enum on a text column.
            if let Some((_, file)) = facts.class(cast)
                && let Some(class) = file.class(cast)
                && class.kind == php::ClassKind::Enum
            {
                if class.backing.as_deref() == Some("string") && textual {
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
                        return (Some(FieldType::Enum(name)), None);
                    }
                }
                return keep(format!(
                    "`{}` is cast to the enum `{cast}` ({}-backed) on a `{ty}` column; Laravel Rust stores enums in text columns, so it stays its column type",
                    column.name,
                    class.backing.as_deref().unwrap_or("pure")
                ));
            }
            keep(format!(
                "`{}` has the custom cast `{cast}`; kept as its column type",
                column.name
            ))
        }
    }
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
        "tinyint" if ty.contains("(1)") => FieldType::Bool,
        "boolean" | "bool" => FieldType::Bool,
        "integer" | "int" | "bigint" | "smallint" | "tinyint" | "mediumint" => FieldType::I64,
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
fn auth_model(facts: &Facts) -> String {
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

    /// An app with one model on `tides`, and `config/app.php` holding `timezone` as given (no file
    /// when `None`: Laravel's default, `env('APP_TIMEZONE', 'UTC')`).
    fn app(timezone: Option<&str>) -> (tempfile::TempDir, Facts) {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        std::fs::write(
            app.join("php-facts.json"),
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": [{"class": "App\\Models\\Tide", "raw": {"table": "tides", "attributes": [{"name": "noted_at", "cast": "datetime"}, {"name": "logged_at", "cast": "datetime"}, {"name": "seen_at", "cast": "datetime"}]}}]}}"#,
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
        for (name, body) in [
            (
                "Base",
                "class Base extends \\Illuminate\\Database\\Eloquent\\Model {}",
            ),
            ("Stamps", "trait Stamps {}"),
            ("Tide", "class Tide extends Base { use Stamps; }"),
            (
                "Reef",
                "use Pkg\\Model;\n\nclass Reef extends Model { use Stamps; }",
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
}
