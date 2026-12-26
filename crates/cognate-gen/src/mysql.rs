//! MySQL 8.4 base tables. The catalog and saved schemas pass through the same
//! validation before either target can emit SQL.
use std::collections::BTreeMap;
use std::process::Command;

use serde::Deserialize;

use crate::ir::FieldType;
use crate::schema::{Column, DbSchema, ForeignKey, Index, SCHEMA, Table, View};
use crate::{Error, Result};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Entry {
    Server {
        version: String,
    },
    Table {
        table: String,
        engine: String,
        collation: String,
        options: String,
    },
    Column {
        table: String,
        column: Column,
        extra: String,
        collation: Option<String>,
    },
    Key {
        table: String,
        name: String,
        column: Option<String>,
        unique: u8,
        supported: u8,
    },
    Reference {
        table: String,
        name: String,
        column: String,
        target: String,
        field: String,
        delete_rule: String,
        update_rule: String,
        local: u8,
    },
    View {
        view: String,
    },
    Unsupported {
        table: String,
        feature: String,
    },
}

/// The schema of a tenant's tables in what was read. The name of the tenant's database stays out
/// of the output: every tenant's gives the same files.
pub(crate) const TENANT: &str = "tenant";

/// The schemas when a tenant's database was read. A central table carries none, as in a database
/// alone.
pub(crate) const SIDES: [&str; 2] = ["central", TENANT];

/// Read the application's database and, with stancl/tenancy, the one of a tenant.
pub fn read(database: &str, tenant: Option<&str>) -> Result<DbSchema> {
    let mut schema = read_one(database)?;
    if let Some(tenant) = tenant {
        if tenant == database {
            return Err(Error::new(
                "--tenant-database names the application's own database".into(),
            ));
        }
        schema.add_tenant(read_one(tenant)?);
        ddl(&schema)?;
    }
    Ok(schema)
}

/// Read a single database. Keep credentials out of argv, errors and schema files.
fn read_one(database: &str) -> Result<DbSchema> {
    if database.is_empty()
        || !database
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(Error::new(
            "mysql: expects a database name, not a connection URL".into(),
        ));
    }
    let get = |key, default: &str| std::env::var(key).unwrap_or_else(|_| default.to_owned());
    let mut client = Command::new("mysql");
    client.args([
        "--no-defaults",
        "--no-login-paths",
        "--batch",
        "--skip-column-names",
        "--raw",
        "--default-character-set=utf8mb4",
        "--connect-timeout=10",
        "--local-infile=0",
    ]);
    let socket = get("DB_SOCKET", "");
    if socket.is_empty() {
        client
            .arg("--protocol=TCP")
            .arg(format!("--host={}", get("DB_HOST", "127.0.0.1")))
            .arg(format!("--port={}", get("DB_PORT", "3306")));
    } else {
        client
            .arg("--protocol=SOCKET")
            .arg(format!("--socket={socket}"));
    }
    client
        .arg(format!("--user={}", get("DB_USERNAME", "root")))
        .arg(format!("--database={database}"))
        .arg("--execute")
        .arg(include_str!("mysql.sql"))
        .env_remove("MYSQL_PWD");
    if let Some(password) = std::env::var_os("DB_PASSWORD") {
        client.env("MYSQL_PWD", password);
    }
    let output = client
        .output()
        .map_err(|e| Error::new(format!("starting the MySQL client: {e}")))?;
    if !output.status.success() {
        return Err(Error::new(format!(
            "MySQL catalog query failed ({}). Check the MySQL 8.4 client, DB_* settings and catalog privileges.",
            output.status
        )));
    }
    catalog(
        &String::from_utf8(output.stdout)
            .map_err(|_| Error::new("non-UTF-8 MySQL catalog".into()))?,
    )
}

fn unsupported(table: &str, item: &str) -> Error {
    Error::new(format!("unsupported MySQL schema at {table}: {item}"))
}

fn catalog(text: &str) -> Result<DbSchema> {
    let mut tables = BTreeMap::<String, Table>::new();
    let mut views = Vec::new();
    let mut checked = false;
    for (line, raw) in text.lines().enumerate() {
        let entry: Entry = serde_json::from_str(raw)
            .map_err(|e| Error::new(format!("invalid MySQL catalog row {}: {e}", line + 1)))?;
        match entry {
            Entry::Server { version } => {
                if !version.starts_with("8.4.") || version.to_ascii_lowercase().contains("mariadb")
                {
                    return Err(unsupported("server", "expected MySQL 8.4"));
                }
                checked = true;
            }
            Entry::Table {
                table,
                engine,
                collation,
                options,
            } => {
                if engine != "InnoDB" || !options.is_empty() {
                    return Err(unsupported(
                        &table,
                        &format!("engine {engine}, options {options}"),
                    ));
                }
                tables.insert(
                    table.clone(),
                    Table {
                        name: table,
                        schema: None,
                        mysql_collation: Some(collation),
                        columns: Vec::new(),
                        indexes: Vec::new(),
                        foreign_keys: Vec::new(),
                        primary_key: Vec::new(),
                    },
                );
            }
            Entry::Column {
                table,
                mut column,
                extra,
                collation,
            } => {
                let t = lookup(&mut tables, &table)?;
                if collation.is_some() && collation != t.mysql_collation {
                    return Err(unsupported(
                        &table,
                        &format!("{} has a different collation", column.name),
                    ));
                }
                match extra.as_str() {
                    "" => {}
                    "auto_increment" => column.auto_increment = true,
                    "DEFAULT_GENERATED"
                        if column.default.as_deref().is_some_and(current_timestamp)
                            && temporal(&column.ty) => {}
                    "DEFAULT_GENERATED"
                        if column.ty == "json"
                            && column.default.as_deref().and_then(json_default).is_some() => {}
                    _ => return Err(unsupported(&table, &format!("{}: {extra}", column.name))),
                }
                t.columns.push(column);
            }
            Entry::Key {
                table,
                name,
                column,
                unique,
                supported,
            } => {
                let t = lookup(&mut tables, &table)?;
                let column = column
                    .filter(|_| supported == 1)
                    .ok_or_else(|| unsupported(&table, &format!("index {name}")))?;
                if name == "PRIMARY" {
                    t.primary_key.push(column);
                } else if let Some(index) = t.indexes.iter_mut().find(|i| i.name == name) {
                    index.columns.push(column);
                } else {
                    t.indexes.push(Index {
                        name,
                        columns: vec![column],
                        unique: unique == 1,
                        primary: false,
                        partial: false,
                        expression: false,
                        method: None,
                    });
                }
            }
            Entry::Reference {
                table,
                name,
                column,
                target,
                field,
                delete_rule,
                update_rule,
                local,
            } => {
                if local != 1 {
                    return Err(unsupported(
                        &table,
                        &format!("cross-database foreign key {name}"),
                    ));
                }
                let t = lookup(&mut tables, &table)?;
                if let Some(fk) = t.foreign_keys.iter_mut().find(|f| f.name == name) {
                    fk.columns.push(column);
                    fk.foreign_columns.push(field);
                } else {
                    t.foreign_keys.push(ForeignKey {
                        name,
                        columns: vec![column],
                        foreign_schema: None,
                        foreign_table: target,
                        foreign_columns: vec![field],
                        on_delete: delete_rule,
                        on_update: update_rule,
                    });
                }
            }
            // Its text has the name of the database read, which stays out of the output.
            Entry::View { view } => views.push(View {
                schema: None,
                name: view,
                definition: String::new(),
                materialized: false,
            }),
            Entry::Unsupported { table, feature } => return Err(unsupported(&table, &feature)),
        }
    }
    if !checked {
        return Err(unsupported("server", "missing version"));
    }
    let mut schema = DbSchema {
        schema: SCHEMA.to_owned(),
        driver: "mysql".into(),
        schemas: Vec::new(),
        tables: tables.into_values().collect(),
        views,
    };
    schema.normalize();
    ddl(&schema)?;
    Ok(schema)
}

fn lookup<'a>(tables: &'a mut BTreeMap<String, Table>, name: &str) -> Result<&'a mut Table> {
    tables
        .get_mut(name)
        .ok_or_else(|| unsupported(name, "table missing from catalog"))
}

// The type also appears in generated SQL. Accept complete catalog spellings only.
pub(crate) fn field_type(ty: &str) -> Option<FieldType> {
    let sized = |name: &str, max: u16| {
        ty.strip_prefix(name)
            .and_then(|v| v.strip_prefix('('))
            .and_then(|v| v.strip_suffix(')'))
            .is_some_and(|n| {
                n.bytes().all(|b| b.is_ascii_digit())
                    && n.parse::<u16>().is_ok_and(|n| (1..=max).contains(&n))
            })
    };
    Some(match ty {
        "json" => FieldType::Json,
        "bigint" | "bigint unsigned" | "int unsigned" => FieldType::I64,
        "int" | "smallint unsigned" | "mediumint" | "mediumint unsigned" => FieldType::I32,
        "smallint" | "tinyint" | "tinyint unsigned" | "tinyint(1)" => FieldType::I16,
        "text" | "longtext" | "mediumtext" | "tinytext" => FieldType::Text,
        _ if sized("varchar", 16383) || sized("char", 255) => FieldType::Text,
        _ if temporal(ty) => FieldType::Timestamp,
        "date" => FieldType::Date,
        "double" | "double unsigned" => FieldType::F64,
        "float" | "float unsigned" => FieldType::F32,
        _ if decimal(ty).is_some() => FieldType::Decimal,
        _ => return None,
    })
}

/// The precision and scale of `decimal(p,s)`, signed or not.
pub(crate) fn decimal(ty: &str) -> Option<(u32, u32)> {
    let ty = ty.strip_suffix(" unsigned").unwrap_or(ty);
    let (p, s) = ty
        .strip_prefix("decimal(")?
        .strip_suffix(')')?
        .split_once(',')?;
    let number = |n: &str| {
        n.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| n.parse::<u32>().ok())
            .flatten()
    };
    let (p, s) = (number(p)?, number(s)?);
    ((1..=65).contains(&p) && s <= 30 && s <= p).then_some((p, s))
}

/// A column that holds whole numbers, of any width and with or without a sign. The database
/// checks the range of what is written.
pub(crate) fn integer(ty: &str) -> bool {
    matches!(
        field_type(ty),
        Some(FieldType::I16 | FieldType::I32 | FieldType::I64)
    )
}

pub(crate) fn supported_collation(collation: &str) -> bool {
    matches!(
        collation,
        "utf8mb4_unicode_ci" | "utf8mb4_0900_ai_ci" | "utf8mb4_general_ci" | "utf8mb4_bin"
    )
}

pub(crate) fn temporal(ty: &str) -> bool {
    matches!(
        ty,
        "timestamp" | "datetime" | "timestamp(0)" | "datetime(0)" | "timestamp(6)" | "datetime(6)"
    )
}

fn current_timestamp(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "current_timestamp" | "current_timestamp()" | "current_timestamp(6)"
    )
}

/// The text of a JSON column's `DEFAULT ('..')`, which the catalog spells `_utf8mb4\'..\'`.
/// Another expression, or text with an escape of its own, isn't read.
fn json_default(value: &str) -> Option<&str> {
    let text = value.strip_prefix("_utf8mb4\\'")?.strip_suffix("\\'")?;
    (!text.contains(['\'', '\\']) && !text.chars().any(char::is_control)).then_some(text)
}

fn ident(s: &str) -> String {
    format!("`{}`", s.replace('`', "``"))
}

fn names(table: &Table, columns: &[String]) -> Result<String> {
    if columns.is_empty()
        || columns
            .iter()
            .any(|name| !table.columns.iter().any(|c| c.name == *name))
    {
        return Err(unsupported(&table.name, "missing key column"));
    }
    Ok(columns
        .iter()
        .map(|c| ident(c))
        .collect::<Vec<_>>()
        .join(", "))
}

fn column_sql(table: &Table, column: &Column) -> Result<String> {
    let ty = &column.ty;
    let bad = |reason: &str| unsupported(&table.name, &format!("{} ({ty}): {reason}", column.name));
    if column.generated || column.user_defined || field_type(ty).is_none() {
        return Err(bad("column type or generation"));
    }
    let mut sql = format!(
        "{} {ty} {}",
        ident(&column.name),
        if column.nullable { "NULL" } else { "NOT NULL" }
    );
    if let Some(value) = &column.default {
        if ty == "json" {
            let text = json_default(value).ok_or_else(|| bad("JSON default expression"))?;
            sql.push_str(&format!(" DEFAULT (_utf8mb4'{text}')"));
        } else if temporal(ty) && current_timestamp(value) {
            sql.push_str(&format!(" DEFAULT {value}"));
        } else {
            // The catalog supplies unquoted values. Keep them literal in either SQL escape mode.
            if value.contains('\\') || value.chars().any(char::is_control) {
                return Err(bad("default with escapes"));
            }
            sql.push_str(&format!(" DEFAULT '{}'", value.replace('\'', "''")));
        }
    }
    if column.auto_increment {
        if !matches!(
            field_type(ty),
            Some(FieldType::I16 | FieldType::I32 | FieldType::I64)
        ) || column.nullable
            || column.default.is_some()
            || table.primary_key.first() != Some(&column.name)
        {
            return Err(bad("AUTO_INCREMENT outside a primary key"));
        }
        sql.push_str(" AUTO_INCREMENT");
    }
    Ok(sql)
}

/// Emit keys with each table, then foreign keys after all the referenced tables exist. Views stay
/// out: MySQL stores a view's text with the name of its own database in it. A tenant's tables are
/// checked alike, and stay out too: stancl/tenancy creates them in each tenant's database.
pub(crate) fn ddl(schema: &DbSchema) -> Result<Vec<String>> {
    let both = schema.schemas == SIDES;
    if !both && !schema.schemas.is_empty() {
        return Err(unsupported("database", "multiple schemas"));
    }
    let (tenant, central): (Vec<_>, Vec<_>) =
        schema.tables.iter().partition(|t| t.schema.is_some());
    if let Some(table) = tenant
        .iter()
        .find(|t| !both || t.schema.as_deref() != Some(TENANT))
    {
        return Err(unsupported(&table.name, "qualified table"));
    }
    statements(&tenant)?;
    statements(&central)
}

/// The statements that create one database's tables.
fn statements(tables: &[&Table]) -> Result<Vec<String>> {
    let mut create = Vec::new();
    let mut after = Vec::new();
    for table in tables {
        let name = &table.name;
        if table.columns.is_empty() {
            return Err(unsupported(name, "empty table"));
        }
        let collation = table
            .mysql_collation
            .as_deref()
            .ok_or_else(|| unsupported(name, "missing mysql_collation"))?;
        if !supported_collation(collation) {
            return Err(unsupported(name, &format!("collation {collation}")));
        }
        let mut parts = table
            .columns
            .iter()
            .map(|c| column_sql(table, c))
            .collect::<Result<Vec<_>>>()?;
        if name == "migrations" {
            continue;
        }
        if !table.primary_key.is_empty() {
            parts.push(format!(
                "PRIMARY KEY ({})",
                names(table, &table.primary_key)?
            ));
        }
        for i in &table.indexes {
            if i.expression || i.partial || i.method.is_some() || i.primary {
                return Err(unsupported(name, &format!("index {}", i.name)));
            }
            parts.push(format!(
                "{}KEY {} ({})",
                if i.unique { "UNIQUE " } else { "" },
                ident(&i.name),
                names(table, &i.columns)?
            ));
        }
        create.push(format!(
            "CREATE TABLE {} ({}) ENGINE=InnoDB DEFAULT CHARACTER SET utf8mb4 COLLATE {collation}",
            ident(name),
            parts.join(", ")
        ));
        for fk in &table.foreign_keys {
            let bad = || unsupported(name, &format!("foreign key {}", fk.name));
            let target = tables
                .iter()
                .find(|t| t.name == fk.foreign_table)
                .ok_or_else(bad)?;
            if fk.foreign_schema.is_some()
                || target.name == "migrations"
                || fk.columns.len() != fk.foreign_columns.len()
                || [&fk.on_delete, &fk.on_update].iter().any(|a| {
                    !matches!(
                        a.as_str(),
                        "cascade" | "restrict" | "no action" | "set null"
                    )
                })
            {
                return Err(bad());
            }
            after.push(format!("ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}) ON DELETE {} ON UPDATE {}",
                ident(name), ident(&fk.name), names(table, &fk.columns)?, ident(&target.name),
                names(target, &fk.foreign_columns)?, fk.on_delete, fk.on_update));
        }
    }
    create.extend(after);
    Ok(create)
}

/// A validation rule can query a table even when no model was generated.
pub(crate) fn validation_query(
    rules: &crate::ir::PhpRules,
    app: &crate::body::AppCtx<'_>,
) -> Option<&'static str> {
    use crate::ir::PhpRule;
    rules
        .fields
        .iter()
        .flat_map(|f| f.rules.iter().map(move |r| (&f.key, r)))
        .find_map(|(key, r)| {
            let (PhpRule::Text(text) | PhpRule::Ignoring { rule: text, .. }) = r else {
                return None;
            };
            text.split('|').find_map(|part| {
                let name = part.split(':').next()?.trim();
                if let Some((_, params)) = part.split_once(':') {
                    let mut target = params.split(',');
                    let table = target.next()?;
                    let field = target.next().unwrap_or(key);
                    if target.next().is_none()
                        && app.models.values().any(|m| {
                            m.table == table
                                && m.fields.iter().any(|f| {
                                    f.name == field
                                        && f.column.is_none()
                                        && ((name.eq_ignore_ascii_case("unique")
                                            && f.ty == FieldType::Text
                                            && !f.json_text)
                                            || (name.eq_ignore_ascii_case("exists")
                                                && field == "id"))
                                })
                        })
                    {
                        return None;
                    }
                }
                if name.eq_ignore_ascii_case("unique") {
                    Some("unique validation")
                } else if name.eq_ignore_ascii_case("exists") {
                    Some("exists validation")
                } else {
                    None
                }
            })
        })
}

/// Complete literal rows, for a model that does not add timestamps.
/// MySQL determines conflicts from *all* unique keys, even when PHP names
/// only the primary key. Let the engine resolve them in one statement.
#[derive(Debug, Clone, PartialEq)]
pub struct Upsert {
    pub table: String,
    pub rows: Vec<(i64, BTreeMap<String, String>)>,
    pub update: String,
}

pub(crate) fn upsert(
    expr: &crate::php::Expr,
    ctx: &crate::body::AppCtx<'_>,
) -> Option<crate::body::AppQuery> {
    use crate::body::{AppQuery, QEnd};
    use crate::php::Expr;
    let Expr::StaticCall {
        class,
        method,
        args,
    } = expr
    else {
        return None;
    };
    if method != "upsert" || args.len() != 3 || ctx.driver != Some(crate::ir::Driver::MySql) {
        return None;
    }
    let model = ctx.models.get(ctx.structs.get(class)?)?;
    if model.writes.stamps_unknown(true).is_some()
        || model.writes.stamps("updated_at")
        || model.writes.stamps("created_at")
        || model.soft
    {
        return None;
    }
    fn only(expr: &Expr) -> Option<&Expr> {
        let Expr::Array(items) = expr else {
            return None;
        };
        let [item] = items.as_slice() else {
            return None;
        };
        (item.key.is_none() && !item.spread).then_some(&item.value)
    }
    let Expr::Array(input) = Expr::positional(args, 0)? else {
        return None;
    };
    if only(Expr::positional(args, 1)?)?.as_str()? != "id" || input.is_empty() {
        return None;
    }
    let update = only(Expr::positional(args, 2)?)?.as_str()?;
    let mut rows = Vec::with_capacity(input.len());
    for value in input {
        let Expr::Array(row) = &value.value else {
            return None;
        };
        if value.key.is_some() || value.spread || row.len() != model.fields.len() {
            return None;
        }
        let mut id = None;
        let mut text = BTreeMap::new();
        for item in row {
            let key = item.key.as_ref()?.as_str()?;
            let field = model
                .fields
                .iter()
                .find(|f| f.name == key && f.column.is_none())?;
            if item.spread {
                return None;
            }
            match (&item.value, key) {
                (Expr::Int(value), "id") if *value > 0 && id.is_none() => id = Some(*value),
                (Expr::Str(value), _) if field.ty == FieldType::Text && !field.json_text => {
                    if text.insert(key.to_owned(), value.clone()).is_some() {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if !text.contains_key(update) {
            return None;
        }
        rows.push((id?, text));
    }
    let mut q = AppQuery::of(&model.name, class);
    q.soft = false;
    q.end = QEnd::MySqlUpsert(Box::new(Upsert {
        table: model.table.clone(),
        rows,
        update: update.to_owned(),
    }));
    Some(q)
}

pub(crate) fn integer_column(model: &crate::ir::Model, key: &str) -> bool {
    model.fields.iter().any(|f| {
        f.column.as_deref().unwrap_or(&f.name) == key
            && matches!(f.ty, FieldType::I16 | FieldType::I32 | FieldType::I64)
    })
}

pub(crate) fn integer_count_keys(
    parent: &crate::ir::Model,
    child: &crate::ir::Model,
    relation: &crate::ir::Relation,
) -> bool {
    let integer = integer_column;
    if let Some(pivot) = &relation.pivot {
        integer(parent, &pivot.own_key) && integer(child, &pivot.related_key)
    } else {
        relation
            .keys
            .as_ref()
            .is_some_and(|(foreign, local)| integer(parent, local) && integer(child, foreign))
    }
}

/// Whether `relation` of `owner` joins on integers alone. SQL compares text by the column's
/// collation, and rows loaded together are matched to their models by the exact text.
pub(crate) fn integer_keys(
    owner: &crate::ir::Model,
    relation: &crate::ir::Relation,
    models: &BTreeMap<String, crate::ir::Model>,
) -> bool {
    use crate::ir::RelationKind;
    let related = models.get(&relation.target);
    match relation.kind {
        RelationKind::BelongsTo => relation.keys.as_ref().is_some_and(|(foreign, key)| {
            integer_column(owner, foreign) && related.is_some_and(|m| integer_column(m, key))
        }),
        RelationKind::HasOne | RelationKind::HasMany | RelationKind::BelongsToMany => {
            related.is_some_and(|m| integer_count_keys(owner, m, relation))
        }
        RelationKind::MorphTo => integer_column(owner, &format!("{}_id", relation.field)),
        RelationKind::MorphOne | RelationKind::MorphMany => {
            integer_column(owner, "id")
                && relation.morph_field.as_ref().is_some_and(|(_, name)| {
                    related.is_some_and(|m| integer_column(m, &format!("{name}_id")))
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"kind":"server","version":"8.4.13"}
{"kind":"table","table":"posts","engine":"InnoDB","collation":"utf8mb4_unicode_ci","options":""}
{"kind":"column","table":"posts","column":{"name":"id","type":"bigint unsigned","nullable":false},"extra":"auto_increment"}
{"kind":"column","table":"posts","column":{"name":"status","type":"varchar(255)","nullable":false,"default":"author's draft"},"extra":"","collation":"utf8mb4_unicode_ci"}
{"kind":"column","table":"posts","column":{"name":"published_at","type":"timestamp","nullable":true},"extra":""}
{"kind":"key","table":"posts","name":"PRIMARY","column":"id","unique":1,"supported":1}
{"kind":"key","table":"posts","name":"by_status","column":"status","unique":0,"supported":1}
{"kind":"key","table":"posts","name":"by_status","column":"id","unique":0,"supported":1}"#;

    #[test]
    fn mysql_catalog_round_trip_preserves_keys_and_defaults() {
        let schema = catalog(SAMPLE).unwrap();
        let bytes = serde_json::to_vec(&schema).unwrap();
        let saved: DbSchema = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(schema, saved);
        let sql = ddl(&saved).unwrap();
        assert_eq!(sql.len(), 1);
        for part in [
            "`id` bigint unsigned NOT NULL AUTO_INCREMENT",
            "DEFAULT 'author''s draft'",
            "`published_at` timestamp NULL",
            "PRIMARY KEY (`id`)",
            "KEY `by_status` (`status`, `id`)",
            "COLLATE utf8mb4_unicode_ci",
        ] {
            assert!(sql[0].contains(part), "{part}: {sql:?}");
        }
    }

    #[test]
    fn a_mysql_view_does_not_stop_the_catalog() {
        let row = r#"{"kind":"view","view":"drafts"}"#;
        let schema = catalog(&format!("{SAMPLE}\n{row}")).unwrap();
        assert_eq!(schema.views.len(), 1);
        assert_eq!(schema.views[0].name, "drafts");
        // Its columns are unknown: a model on it has no table to read.
        assert!(schema.table("drafts").is_none());
        assert_eq!(
            ddl(&schema).unwrap(),
            ddl(&catalog(SAMPLE).unwrap()).unwrap()
        );
    }

    #[test]
    fn a_tenants_tables_stay_apart_from_the_central_ones() {
        let mut schema = catalog(SAMPLE).unwrap();
        let alone = ddl(&schema).unwrap();
        let mut tenant = catalog(&SAMPLE.replace("posts", "drafts")).unwrap();
        tenant.tables.insert(0, schema.tables[0].clone());
        schema.add_tenant(tenant);
        let saved = serde_json::to_vec(&schema).unwrap();
        let mut schema: DbSchema = serde_json::from_slice(&saved).unwrap();
        let sides: Vec<_> = schema
            .tables
            .iter()
            .map(|t| (t.schema.as_deref(), t.name.as_str()))
            .collect();
        assert_eq!(
            sides,
            [
                (None, "posts"),
                (Some("tenant"), "drafts"),
                (Some("tenant"), "posts")
            ]
        );
        // The base migration creates the central tables alone.
        assert_eq!(ddl(&schema).unwrap(), alone);
        assert!(!schema.differs("posts") && !schema.differs("drafts"));

        // The same name in both, with other columns: neither can stand for the other.
        schema.tables[2].columns[1].nullable = true;
        assert!(schema.differs("posts"));

        // A tenant's table is checked as strictly as a central one.
        schema.tables[1].columns[1].ty = "enum('x','y')".into();
        assert!(ddl(&schema).unwrap_err().to_string().contains("drafts"));
        schema.tables.truncate(1);
        schema.tables[0].schema = Some("other".into());
        assert!(ddl(&schema).is_err());
    }

    #[test]
    fn mysql_number_date_and_json_columns_keep_their_type_and_default() {
        let table = |ty: &str, default: &str| {
            let mut schema = catalog(SAMPLE).unwrap();
            let column = &mut schema.tables[0].columns[1];
            column.ty = ty.into();
            column.default = Some(default.into());
            ddl(&schema)
        };
        for (ty, default, want) in [
            (
                "decimal(8,2) unsigned",
                "0.50",
                "decimal(8,2) unsigned NOT NULL DEFAULT '0.50'",
            ),
            ("double", "0.91", "double NOT NULL DEFAULT '0.91'"),
            (
                "float unsigned",
                "1.5",
                "float unsigned NOT NULL DEFAULT '1.5'",
            ),
            ("date", "2026-01-02", "date NOT NULL DEFAULT '2026-01-02'"),
            (
                "json",
                r"_utf8mb4\'{}\'",
                "json NOT NULL DEFAULT (_utf8mb4'{}')",
            ),
        ] {
            let sql = table(ty, default).unwrap();
            assert!(
                sql[0].contains(&format!("`status` {want}")),
                "{want}: {sql:?}"
            );
        }
        for value in [r"_utf8mb4\'a\\'b\'", "json_object()", r"_latin1\'{}\'"] {
            assert!(table("json", value).is_err(), "{value}");
        }
    }

    #[test]
    fn mysql_foreign_keys_follow_tables_and_keep_the_column_order() {
        let mut schema = catalog(SAMPLE).unwrap();
        let mut link = schema.tables[0].clone();
        link.name = "post`tag".into();
        link.columns[0].auto_increment = false;
        link.primary_key.push("status".into());
        link.foreign_keys.push(ForeignKey {
            name: "post_fk".into(),
            columns: vec!["id".into()],
            foreign_schema: None,
            foreign_table: "posts".into(),
            foreign_columns: vec!["id".into()],
            on_delete: "cascade".into(),
            on_update: "restrict".into(),
        });
        schema.tables.insert(0, link);
        let sql = ddl(&schema).unwrap();
        assert!(sql[0].contains("PRIMARY KEY (`id`, `status`)"));
        assert!(sql[1].starts_with("CREATE TABLE `posts`"));
        assert_eq!(
            sql[2],
            "ALTER TABLE `post``tag` ADD CONSTRAINT `post_fk` FOREIGN KEY (`id`) REFERENCES `posts` (`id`) ON DELETE cascade ON UPDATE restrict"
        );
        schema.tables[0].foreign_keys[0].on_delete = "set default".into();
        assert!(ddl(&schema).is_err());
    }

    #[test]
    fn mysql_rejects_unsupported_metadata_instead_of_losing_it() {
        for (from, to, why) in [
            ("8.4.13", "10.6.0-MariaDB", "server"),
            ("InnoDB", "MyISAM", "posts"),
            ("varchar(255)", "enum('x','y')", "status"),
            ("varchar(255)", "float(7,3)", "status"),
            ("varchar(255)", "decimal(5)", "status"),
            ("varchar(255)", "decimal(2,3)", "status"),
            ("auto_increment", "on update CURRENT_TIMESTAMP", "id"),
            (
                r#""unique":1,"supported":1"#,
                r#""unique":1,"supported":0"#,
                "PRIMARY",
            ),
            (
                r#""unique":0,"supported":1"#,
                r#""unique":0,"supported":0"#,
                "by_status",
            ),
        ] {
            let error = catalog(&SAMPLE.replace(from, to)).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
        }
        let mut saved = catalog(SAMPLE).unwrap();
        saved.tables[0].columns[1].ty = "varchar(2) not null, extra int".into();
        assert!(ddl(&saved).is_err());
        assert!(read("//host/database", None).is_err());
    }
}
