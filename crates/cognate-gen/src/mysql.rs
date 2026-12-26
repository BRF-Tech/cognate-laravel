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

/// The field of a column that holds whole numbers, with a `boolean` cast or without one.
fn whole_field<'a>(model: &'a crate::ir::Model, name: &str) -> Option<&'a crate::ir::Field> {
    model.fields.iter().find(|f| {
        f.name == name
            && f.column.is_none()
            && matches!(
                f.ty,
                FieldType::I16 | FieldType::I32 | FieldType::I64 | FieldType::Bool
            )
    })
}

/// A whole number compared with a column of whole numbers, or `true` and `false` with one that
/// has a `boolean` cast: PHP binds both as integers.
fn compared(model: &crate::ir::Model, col: &crate::php::Arg, value: &crate::php::Expr) -> bool {
    use crate::php::Expr;
    let Some(field) = col.value.as_str().and_then(|name| whole_field(model, name)) else {
        return false;
    };
    match value {
        Expr::Int(_) => field.ty != FieldType::Bool,
        Expr::Bool(_) => field.ty == FieldType::Bool,
        _ => false,
    }
}

/// Check the complete chain, including literal argument kinds. A nested
/// expression may issue unrelated queries or mutate a row.
fn verified_collection(
    object: &crate::php::Expr,
    end: &str,
    ctx: &crate::body::AppCtx<'_>,
) -> bool {
    use crate::php::Expr;
    let (query, locked) = match object {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } if matches!(method.as_str(), "lockForUpdate" | "sharedLock")
            && args.is_empty()
            && end == "get" =>
        {
            (object.as_ref(), true)
        }
        _ => (object, false),
    };
    let Expr::StaticCall {
        class,
        method,
        args,
    } = query
    else {
        return false;
    };
    let Some(model) = ctx.structs.get(class).and_then(|name| ctx.models.get(name)) else {
        return false;
    };
    if args.iter().any(|a| a.spread || a.name.is_some()) {
        return false;
    }
    let text = |col: &str| {
        model.fields.iter().any(|field| {
            field.name == col
                && field.column.is_none()
                && field.ty == FieldType::Text
                && !field.json_text
        })
    };
    let integer = |col: &crate::php::Arg| {
        col.value
            .as_str()
            .is_some_and(|name| whole_field(model, name).is_some())
    };
    match (locked, method.as_str(), end, args.as_slice()) {
        (false, "orderBy", "get", [col]) => col.value.as_str().is_some_and(text) || integer(col),
        (false, "where", "get" | "first", [col, value]) if compared(model, col, &value.value) => {
            true
        }
        (false, "where", "get" | "first", [col, op, value]) => {
            integer(col)
                && matches!(
                    op.value.as_str(),
                    Some("<" | "<=" | ">" | ">=" | "!=" | "=")
                )
                && matches!(value.value, Expr::Int(_))
                || end == "get"
                    && col.value.as_str().is_some_and(text)
                    && op.value.as_str() == Some("like")
                    && matches!(value.value, Expr::Str(_))
        }
        (false, "where", "first", [col, value]) => {
            col.value.as_str().is_some_and(text) && matches!(value.value, Expr::Str(_))
        }
        (true, "where", "get", [col, value]) => {
            col.value.as_str() == Some("id") && matches!(value.value, Expr::Int(_))
        }
        _ => false,
    }
}

/// Only a direct deletion of the bound model followed by the measured 204
/// response. In particular, a failure translating a later operation must
/// never leave the delete in the generated handler.
fn bound_delete(f: &crate::php::FunctionLike, ctx: &crate::body::AppCtx<'_>) -> bool {
    use crate::php::{Expr, Stmt};
    let [param] = f.params.as_slice() else {
        return false;
    };
    let [
        Stmt::Expr(
            _,
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            },
        ),
        Stmt::Return(
            _,
            Some(Expr::MethodCall {
                object: response,
                method: reply,
                args: values,
                nullsafe: false,
            }),
        ),
    ] = f.body.as_slice()
    else {
        return false;
    };
    !param.nullable
        && !param.by_ref
        && !param.variadic
        && param.default.is_none()
        && param
            .hint
            .as_deref()
            .and_then(|class| ctx.structs.get(class))
            .is_some_and(|name| ctx.models.contains_key(name))
        && matches!(object.as_ref(),Expr::Var(name) if *name == param.name)
        && method == "delete"
        && args.is_empty()
        && matches!(response.as_ref(),Expr::Call(fun,a) if fun=="response" && a.is_empty())
        && ((reply == "noContent" && values.is_empty())
            || (reply == "json"
                && values.len() == 2
                && Expr::positional(values, 0) == Some(&Expr::Null)
                && Expr::positional(values, 1) == Some(&Expr::Int(204))))
}

/// The affected-row comparison covers a literal text assignment on a
/// non-stamping model or a literal replacement for the timestamp itself.
fn counted_update(
    query: &crate::php::Expr,
    args: &[crate::php::Arg],
    ctx: &crate::body::AppCtx<'_>,
) -> bool {
    use crate::php::Expr;
    let Expr::StaticCall {
        class,
        method,
        args: filter,
    } = query
    else {
        return false;
    };
    let Some(model) = ctx.structs.get(class).and_then(|name| ctx.models.get(name)) else {
        return false;
    };
    let Some(Expr::Array(items)) = Expr::positional(args, 0) else {
        return false;
    };
    let [item] = items.as_slice() else {
        return false;
    };
    model.writes.stamps_unknown(false).is_none()
        && method == "where"
        && filter.len() == 2
        && Expr::positional(filter, 0).and_then(Expr::as_str) == Some("id")
        && matches!(Expr::positional(filter, 1), Some(Expr::Int(_)))
        && args.len() == 1
        && !item.spread
        && matches!(item.value, Expr::Str(_))
        && item.key.as_ref().and_then(Expr::as_str).is_some_and(|col| {
            model.fields.iter().any(|field| {
                field.name == col
                    && field.column.is_none()
                    && ((!model.writes.stamps("updated_at")
                        && field.ty == FieldType::Text
                        && !field.json_text)
                        || (col == "updated_at"
                            && field.ty == FieldType::Timestamp
                            && field.uncast_time.is_none()))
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

/// Check the complete action. Never authorize an arbitrary expression
/// just because one of its subexpressions is an approved query.
pub(crate) fn verified_action(f: &crate::php::FunctionLike, ctx: &crate::body::AppCtx<'_>) -> bool {
    use crate::php::{Expr, Stmt};
    let [Stmt::Return(_, Some(value))] = f.body.as_slice() else {
        return bound_delete(f, ctx);
    };
    let (value, json) = match value {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } if method == "json"
            && matches!(object.as_ref(),Expr::Call(fun,a) if fun=="response" && a.is_empty())
            && args.len() == 1
            && !args[0].spread
            && args[0].name.is_none() =>
        {
            (&args[0].value, true)
        }
        _ => (value, false),
    };
    let known = |class: &str| ctx.structs.get(class).and_then(|name| ctx.models.get(name));
    match (f.params.as_slice(), value) {
        ([], _) if json && upsert(value, ctx).is_some() => true,
        (
            [],
            Expr::StaticCall {
                class,
                method,
                args,
            },
        ) if method == "all" && args.is_empty() => known(class).is_some(),
        (
            [],
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            },
        ) if args.is_empty() => verified_collection(object, method, ctx),
        (
            [],
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            },
        ) if json && method == "update" => counted_update(object, args, ctx),
        ([param], Expr::Var(name)) => {
            param.name == *name
                && !param.nullable
                && param.default.is_none()
                && !param.variadic
                && !param.by_ref
                && param.hint.as_deref().and_then(known).is_some()
        }
        _ => false,
    }
}

fn integer_column(model: &crate::ir::Model, key: &str) -> bool {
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

/// The Eloquent calls that read or write a model's row or its relations.
const MODEL_CALLS: &[&str] = &[
    "attach",
    "create",
    "decrement",
    "delete",
    "detach",
    "fill",
    "forceDelete",
    "forceFill",
    "fresh",
    "increment",
    "load",
    "loadCount",
    "loadExists",
    "loadMissing",
    "push",
    "refresh",
    "restore",
    "save",
    "saveOrFail",
    "saveQuietly",
    "sync",
    "syncWithoutDetaching",
    "toggle",
    "touch",
    "update",
    "updateOrFail",
    "updateQuietly",
];

/// What a middleware's `handle()` asks the database that wasn't measured there. A request's
/// value keeps its JSON type in PHP, and MySQL compares a number with a text column as numbers:
/// only a text column compared with what is text in PHP passes. The methods of the app it calls
/// have their own check ([`nested_query`]).
pub(crate) fn middleware_query(
    f: &crate::php::FunctionLike,
    app: &crate::body::AppCtx<'_>,
) -> Option<String> {
    use crate::php::{self, Expr};
    let relations = || {
        app.models
            .values()
            .flat_map(|m| m.relations.iter().map(move |r| (m, r)))
    };
    let is_model =
        |class: &str| app.kept_models.contains_key(class) || app.structs.contains_key(class);
    let mut checked: Vec<*const Expr> = Vec::new();
    let mut found = None;
    for stmt in &f.body {
        php::visit_stmt(stmt, &mut |e| {
            // An outer call is visited before the ones it is called on.
            if let Some(start) = text_lookup(e, f, app) {
                checked.push(start);
            }
            let reason = match e {
                Expr::StaticCall { class, method, .. }
                    if is_model(class)
                        || matches!(class.as_str(), "DB" | "Illuminate\\Support\\Facades\\DB") =>
                {
                    (!checked.contains(&std::ptr::from_ref(e)))
                        .then(|| format!("query {}::{method}", crate::names::basename(class)))
                }
                Expr::New { class, .. } if is_model(class) => {
                    Some(format!("construction of {}", crate::names::basename(class)))
                }
                Expr::MethodCall { method, args, .. }
                    if method.starts_with("validate") && validation_asks(args) =>
                {
                    Some(format!("{method}() with a rule that may ask the database"))
                }
                Expr::StaticCall { class, method, .. }
                    if class.ends_with("\\Validator") || class == "Validator" =>
                {
                    Some(format!("Validator::{method}"))
                }
                Expr::Call(name, _) if name == "validator" => Some("validator()".to_owned()),
                Expr::MethodCall { object, method, .. } if reads_model(object, f) => (MODEL_CALLS
                    .contains(&method.as_str())
                    || relations().any(|(_, r)| r.php_name == *method))
                .then(|| format!("model call {method}")),
                Expr::Prop { object, name, .. } if reads_model(object, f) => relations()
                    .any(|(m, r)| r.php_name == *name && !integer_keys(m, r, &app.models))
                    .then(|| format!("relation {name} without integer keys")),
                _ => None,
            };
            if found.is_none() {
                found = reason;
            }
        });
    }
    found
}

/// Whether `e` may be a model in a middleware: not the request itself or one of its parts, a
/// helper's object or a service.
fn reads_model(e: &crate::php::Expr, f: &crate::php::FunctionLike) -> bool {
    use crate::php::Expr;
    match e {
        Expr::Var(v) => v != "this" && f.params.first().is_none_or(|p| p.name != *v),
        Expr::MethodCall { object, method, .. } => {
            matches!(method.as_str(), "user" | "route") || reads_model(object, f)
        }
        Expr::StaticCall { method, .. } => method == "user",
        Expr::Prop { object, name, .. } => {
            !matches!(
                name.as_str(),
                "attributes" | "cookies" | "headers" | "query" | "server"
            ) && reads_model(object, f)
        }
        Expr::Index(object, _) => reads_model(object, f),
        Expr::Call(name, _) => name == "auth user",
        Expr::New { .. } => false,
        _ => true,
    }
}

/// `Model::where('column', $text)`, any number of times and ordered by the key, up to the call
/// that runs it: the static call it starts from.
fn text_lookup(
    e: &crate::php::Expr,
    f: &crate::php::FunctionLike,
    app: &crate::body::AppCtx<'_>,
) -> Option<*const crate::php::Expr> {
    use crate::php::{Arg, Expr};
    let Expr::MethodCall {
        object,
        method,
        args,
        nullsafe: false,
    } = e
    else {
        return None;
    };
    if !args.is_empty()
        || !matches!(
            method.as_str(),
            "count" | "exists" | "first" | "firstOrFail" | "get"
        )
    {
        return None;
    }
    let link = |model: Option<&crate::ir::Model>, method: &str, args: &[Arg]| match method {
        "query" => args.is_empty(),
        "where" => {
            args.len() == 2
                && Expr::positional(args, 0)
                    .and_then(Expr::as_str)
                    .is_some_and(|column| {
                        model.is_some_and(|m| {
                            m.fields.iter().any(|x| {
                                x.column.as_deref().unwrap_or(&x.name) == column
                                    && x.ty == FieldType::Text
                            })
                        })
                    })
                && Expr::positional(args, 1).is_some_and(|v| is_text(v, f, 0))
        }
        "orderBy" => {
            args.len() == 1 && Expr::positional(args, 0).and_then(Expr::as_str) == Some("id")
        }
        _ => false,
    };
    let mut links = Vec::new();
    let mut at = object.as_ref();
    loop {
        match at {
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => {
                links.push((method, args));
                at = object;
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } => {
                links.push((method, args));
                let model = app.structs.get(class).and_then(|n| app.models.get(n));
                return (model.is_some() && links.iter().all(|(m, a)| link(model, m, a)))
                    .then(|| std::ptr::from_ref(at));
            }
            _ => return None,
        }
    }
}

/// Whether PHP holds `e` as text (or null) whatever the request sent.
fn is_text(e: &crate::php::Expr, f: &crate::php::FunctionLike, depth: u8) -> bool {
    use crate::php::{BinOp, Expr};
    if depth > 4 {
        return false;
    }
    let text = |e: &Expr| is_text(e, f, depth + 1);
    match e {
        Expr::Str(_) | Expr::Interp(_) | Expr::Binary(BinOp::Concat, ..) => true,
        Expr::Call(name, args) => name == "hash" && args.len() == 2,
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } => {
            matches!(&**object, Expr::Var(v) if f.params.first().is_some_and(|p| p.name == *v))
                && matches!(
                    (method.as_str(), args.len()),
                    ("header", 1) | ("bearerToken", 0)
                )
        }
        Expr::Ternary {
            cond,
            then,
            otherwise,
        } => text(then.as_deref().unwrap_or(cond)) && text(otherwise),
        Expr::Var(name) => text_variable(name, f, depth + 1),
        _ => false,
    }
}

/// Functions that take their arguments by value.
const BY_VALUE: &[&str] = &[
    "abort",
    "abort_if",
    "abort_unless",
    "blank",
    "config",
    "filled",
    "hash",
    "hash_equals",
    "in_array",
    "is_null",
    "is_string",
    "mb_strlen",
    "mb_strtolower",
    "redirect",
    "response",
    "str_contains",
    "str_starts_with",
    "strlen",
    "strtolower",
    "strtoupper",
    "trim",
];

/// Whether the variable `name` holds text (or null) wherever `f` reads it: a middleware's own
/// parameter or a plain assignment of text, and nothing else in `f` that could write it.
fn text_variable(name: &str, f: &crate::php::FunctionLike, depth: u8) -> bool {
    use crate::php::{self, AssignOp, Expr, UnOp};
    // PHP gives a parameter after `$next` the route's text, and converts it to the declared type.
    let own = f.params.iter().enumerate().find(|(_, p)| p.name == name);
    if let Some((at, p)) = own
        && (at < 2
            || p.union
            || p.variadic
            || !matches!(p.hint.as_deref(), None | Some("string"))
            || !matches!(p.default, None | Some(Expr::Null | Expr::Str(_))))
    {
        return false;
    }
    let mut known = own.is_some();
    let names = |e: &Expr| {
        let mut hit = false;
        php::visit_expr(e, &mut |x| hit |= matches!(x, Expr::Var(v) if v == name));
        hit
    };
    let mut only = !binds(&f.body, &names, name);
    for stmt in &f.body {
        php::visit_stmt(stmt, &mut |e| match e {
            Expr::Assign { op, target, value } => {
                if matches!(&**target, Expr::Var(v) if v == name) {
                    known = true;
                    only &= *op == AssignOp::Assign && is_text(value, f, depth);
                } else if names(target) {
                    only = false;
                }
            }
            Expr::Unary(
                UnOp::Reference | UnOp::PreInc | UnOp::PreDec | UnOp::PostInc | UnOp::PostDec,
                inner,
            ) => only &= !names(inner),
            Expr::Closure(c) => {
                only &= c.params.iter().all(|p| p.name != name) && !binds(&c.body, &names, name);
            }
            Expr::Unsupported(_) => only = false,
            Expr::Call(called, args) => {
                only &= !matches!(called.as_str(), "extract" | "parse_str")
                    && (BY_VALUE.contains(&called.as_str()) || !passes(args, name));
            }
            Expr::VarCall(_, args) | Expr::VarStaticCall { args, .. } | Expr::New { args, .. } => {
                only &= !passes(args, name);
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } => {
                only &=
                    class.starts_with("Illuminate\\") || method == "where" || !passes(args, name);
            }
            Expr::MethodCall { object, args, .. } => {
                only &= framework_call(object, f) || !passes(args, name);
            }
            _ => {}
        });
    }
    known && only
}

/// Whether a call may write the variable `name`: PHP takes a parameter by reference only from a
/// variable or an element of one.
fn passes(args: &[crate::php::Arg], name: &str) -> bool {
    use crate::php::Expr;
    args.iter().any(|a| {
        let mut at = &a.value;
        while let Expr::Index(inner, _) = at {
            at = inner;
        }
        matches!(at, Expr::Var(v) if v == name)
    })
}

/// Whether a method is called on what the framework gives: the request, a helper's object or a
/// query. The app's own methods may take a parameter by reference.
fn framework_call(object: &crate::php::Expr, f: &crate::php::FunctionLike) -> bool {
    use crate::php::Expr;
    match object {
        Expr::Var(v) => f.params.first().is_some_and(|p| p.name == *v),
        Expr::MethodCall { object, .. } | Expr::Prop { object, .. } => framework_call(object, f),
        Expr::StaticCall { method, .. } => matches!(method.as_str(), "query" | "where"),
        Expr::Call(name, _) => BY_VALUE.contains(&name.as_str()),
        _ => false,
    }
}

/// Whether a statement itself binds the variable `name`: `foreach`, `catch` or `unset()`.
fn binds(body: &[crate::php::Stmt], names: &dyn Fn(&crate::php::Expr) -> bool, name: &str) -> bool {
    use crate::php::Stmt;
    body.iter().any(|s| match s {
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| binds(b, names, name))
                || otherwise.as_ref().is_some_and(|b| binds(b, names, name))
        }
        Stmt::Foreach {
            key, value, body, ..
        } => key.as_ref().is_some_and(names) || names(value) || binds(body, names, name),
        Stmt::While { body, .. } => binds(body, names, name),
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            binds(body, names, name)
                || catches
                    .iter()
                    .any(|c| c.var.as_deref() == Some(name) || binds(&c.body, names, name))
                || finally.as_ref().is_some_and(|b| binds(b, names, name))
        }
        Stmt::Unset(_, all) => all.iter().any(names),
        Stmt::Unsupported(..) => true,
        Stmt::Expr(..) | Stmt::Return(..) | Stmt::Echo(..) | Stmt::Break(_) | Stmt::Continue(_) => {
            false
        }
    })
}

/// Whether a validation call in a middleware may ask the database: an `exists` or `unique` rule,
/// or a rule the source doesn't show.
fn validation_asks(args: &[crate::php::Arg]) -> bool {
    use crate::php::{self, Expr};
    let mut asks = false;
    for a in args {
        php::visit_expr(&a.value, &mut |e| {
            asks |= match e {
                Expr::Str(s) => s.split('|').any(|rule| {
                    let rule = rule.split(':').next().unwrap_or_default().trim();
                    rule.eq_ignore_ascii_case("exists") || rule.eq_ignore_ascii_case("unique")
                }),
                Expr::Array(items) => items.iter().any(|i| i.spread),
                Expr::Int(_) | Expr::Bool(_) | Expr::Null => false,
                _ => true,
            };
        });
    }
    asks
}

/// An application method may hide a query even if the caller has no model
/// argument. The translator resolves the actual implementation (including
/// injected services and policies) before this check. Unresolved calls cannot
/// be treated as pure just because their names also occur in a controller.
pub(crate) fn nested_query(f: &crate::php::FunctionLike) -> Option<String> {
    use crate::php::{self, Expr};
    let mut reason = None;
    for stmt in &f.body {
        php::visit_stmt(stmt, &mut |expr| {
            if reason.is_some() {
                return;
            }
            reason = match expr {
                Expr::StaticCall { class, method, .. } => Some(format!("{class}::{method}")),
                Expr::MethodCall { method, .. } => Some(format!("method {method}")),
                Expr::New { class, .. } => Some(format!("construction of {class}")),
                Expr::Call(name, _) if !matches!(name.as_str(), "count" | "strlen" | "is_null") => {
                    Some(format!("call to {name}"))
                }
                Expr::VarCall(..) | Expr::VarStaticCall { .. } => Some("dynamic call".to_owned()),
                _ => None,
            };
        });
    }
    reason
}

/// A private helper or injected service may be named like a framework
/// operation (for instance, get). Check its source before allowing the name.
fn application_method(
    owner: &str,
    action: &crate::php::FunctionLike,
    app: &crate::body::AppCtx<'_>,
    object: &crate::php::Expr,
    method: &str,
) -> Option<bool> {
    use crate::php::Expr;
    let Expr::Var(name) = object else {
        // A method on a property of the controller has no proved receiver.
        return matches!(object, Expr::Prop { object, .. }
            if matches!(&**object, Expr::Var(v) if v == "this"))
        .then_some(false);
    };
    let class = if name == "this" {
        owner
    } else {
        let class = action
            .params
            .iter()
            .find(|p| p.name == *name)?
            .hint
            .as_deref()?;
        if class == "Illuminate\\Http\\Request" || app.structs.contains_key(class) {
            return None;
        }
        class
    };
    for ty in std::iter::once(class.to_owned()).chain(app.facts.ancestors(class)) {
        if let Some((_, file)) = app.facts.class(&ty)
            && let Some(body) = file.class(&ty).and_then(|c| c.method(method))
        {
            return Some(!body.is_abstract && nested_query(body).is_none());
        }
    }
    Some(false)
}

/// The login and validation passes represent the logged-in user by a local
/// and a validated request property by an indexed read with a null default.
fn validated_text_key(prefix: &[crate::php::Stmt], expr: &crate::php::Expr, column: &str) -> bool {
    use crate::php::{BinOp, Expr};
    matches!(expr, Expr::Binary(BinOp::Coalesce, read, fallback)
        if matches!(fallback.as_ref(), Expr::Null)
            && matches!(read.as_ref(), Expr::Index(object, Some(key))
                if key.as_str() == Some(column)
                    && matches!(object.as_ref(), Expr::Var(var)
                        if crate::form_request::validated_text(prefix, var, column))))
}

/// A single authenticated model write of the path returned by a file store.
/// Neither a builder update nor an arbitrary array of request values qualifies.
fn stored_path_update(
    prefix: &[crate::php::Stmt],
    update: &crate::php::Expr,
    auth: Option<&str>,
) -> bool {
    use crate::php::{AssignOp, Expr, Stmt};
    let Some(auth) = auth else { return false };
    let [
        ..,
        previous,
        Stmt::Expr(
            _,
            Expr::Assign {
                op: AssignOp::Assign,
                target: name,
                value: read,
            },
        ),
    ] = prefix
    else {
        return false;
    };
    if !matches!(name.as_ref(),Expr::Var(v) if v == auth)
        || !matches!(read.as_ref(),Expr::Call(name, args) if name == "auth user" && args.is_empty())
    {
        return false;
    }
    let Stmt::Expr(
        _,
        Expr::Assign {
            op: AssignOp::Assign,
            target,
            value,
        },
    ) = previous
    else {
        return false;
    };
    let Expr::Var(path) = target.as_ref() else {
        return false;
    };
    let Expr::MethodCall {
        object: file,
        method: store,
        args: options,
        nullsafe: false,
    } = value.as_ref()
    else {
        return false;
    };
    let Expr::MethodCall {
        object: user,
        method,
        args,
        nullsafe: false,
    } = update
    else {
        return false;
    };
    let [arg] = args.as_slice() else { return false };
    let Expr::Array(fields) = &arg.value else {
        return false;
    };
    let [field] = fields.as_slice() else {
        return false;
    };
    let request = |expr: &Expr, call: &str, count: usize| {
        matches!(expr, Expr::MethodCall { object, method, args, nullsafe: false }
            if method == call && crate::inputs::is_request(object) && args.len() == count
                && args.iter().all(|a| !a.spread && a.name.is_none() && a.value.as_str().is_some()))
    };
    store == "store"
        && options.len() == 2
        && options
            .iter()
            .all(|a| !a.spread && a.name.is_none() && a.value.as_str().is_some())
        && request(file, "file", 1)
        && matches!(user.as_ref(), Expr::Var(v) if v == auth)
        && method == "update"
        && !arg.spread
        && arg.name.is_none()
        && !field.spread
        && field.key.as_ref().and_then(Expr::as_str).is_some()
        && matches!(&field.value, Expr::Var(name) if name == path)
}

/// Accept only the checked Eloquent query families in controller actions.
/// Individual expressions still have to pass the normal body translator.
/// A raw SQL call, arbitrary builder write or unsupported model anywhere
/// in the action disqualifies the entire sequence before its first effect.
pub(crate) fn controller(
    owner: &str,
    f: &crate::php::FunctionLike,
    app: &crate::body::AppCtx<'_>,
) -> bool {
    use crate::php::{self, Expr};
    let known = |class: &str| app.structs.contains_key(class);
    let mut measured = false;
    let mut safe = true;
    let mut writes = 0;
    let mut validated = false;
    for (index, stmt) in f.body.iter().enumerate() {
        php::visit_stmt(stmt, &mut |expr| match expr {
            Expr::StaticCall {
                class,
                method,
                args,
            } if known(class) => {
                if args.iter().any(|arg| arg.spread || arg.name.is_some()) {
                    safe = false;
                }
                match method.as_str() {
                    "create"
                        if args.len() == 1
                            && (validated || matches!(&args[0].value, Expr::MethodCall { .. })) =>
                    {
                        writes += 1
                    }
                    "orderBy" if verified_collection(expr, "get", app) => (),
                    "withCount" | "with" | "count" | "onlyTrashed" | "published" => (),
                    "where"
                        if args.len() == 2
                            && app
                                .structs
                                .get(class)
                                .and_then(|name| app.models.get(name))
                                .is_some_and(|m| compared(m, &args[0], &args[1].value)) => {}
                    "where"
                        if args.len() == 2
                            && matches!(args[0].value.as_str(), Some("email" | "name"))
                            && match &args[1].value {
                                Expr::Str(_) | Expr::Index(..) | Expr::Prop { .. } => true,
                                Expr::MethodCall { object, method, .. } => {
                                    method == "input" && crate::inputs::is_request(object)
                                }
                                value => {
                                    validated
                                        && args[0].value.as_str().is_some_and(|column| {
                                            validated_text_key(&f.body[..index], value, column)
                                        })
                                }
                            } => {}
                    _ => safe = false,
                }
                measured = true;
            }
            Expr::StaticCall { class, .. }
                if app.kept_models.contains_key(class)
                    || matches!(class.as_str(), "DB" | "Illuminate\\Support\\Facades\\DB") =>
            {
                safe = false
            }
            Expr::New { class, .. } if app.kept_models.contains_key(class) => safe = false,
            Expr::New { class, .. } if known(class) => measured = true,
            Expr::MethodCall { object, method, .. }
                if application_method(owner, f, app, object, method) == Some(false) =>
            {
                safe = false;
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => match method.as_str() {
                "validate" | "validated" | "safe" => validated = true,
                "update"
                    if validated
                        && stored_path_update(
                            &f.body[..index],
                            expr,
                            app.guard.borrow().user.as_deref(),
                        ) =>
                {
                    measured = true;
                    writes += 1;
                }
                "save" | "update" | "delete" | "restore" | "fill" => {
                    let token_delete = method == "delete"
                        && args.is_empty()
                        && matches!(object.as_ref(), Expr::MethodCall { method, args, .. }
                            if method == "currentAccessToken" && args.is_empty());
                    if matches!(
                        object.as_ref(),
                        Expr::StaticCall { .. } | Expr::MethodCall { .. }
                    ) && !token_delete
                    {
                        safe = false;
                    }
                    if method == "update"
                        && matches!(args.first().map(|a| &a.value), Some(Expr::Array(_)))
                    {
                        safe = false;
                    }
                    if method != "fill" {
                        writes += 1;
                    }
                    measured = true;
                }
                // The database adds to the column of the row the model was read from.
                "increment" | "decrement"
                    if matches!(object.as_ref(), Expr::Var(_))
                        && matches!(args.first().map(|a| &a.value), Some(Expr::Str(_)))
                        && (args.len() == 1
                            || args.len() == 2
                                && matches!(&args[1].value, Expr::Int(n) if *n >= 0))
                        && args.iter().all(|a| !a.spread && a.name.is_none()) =>
                {
                    writes += 1;
                    measured = true;
                }
                "load" | "paginate" | "findOrFail" | "sync" | "create" | "comments" | "posts"
                | "tags" => measured = true,
                "where" if args.len() == 3 && args[1].value.as_str() == Some("like") => (),
                "where" if args.len() == 2 && args[0].value.as_str() == Some("user_id") => (),
                "boolean" | "can" | "count" | "createToken" | "currentAccessToken" | "except"
                | "file" | "first" | "get" | "hasFile" | "ignore" | "input" | "integer"
                | "intended" | "invalidate" | "isDirty" | "json" | "latest" | "noContent"
                | "onlyInput" | "orderBy" | "regenerate" | "regenerateToken" | "route"
                | "session" | "store" | "take" | "user" | "when" | "with" | "withErrors"
                | "withQueryString" => (),
                _ => safe = false,
            },
            Expr::Call(name, _) if matches!(name.as_str(), "view" | "redirect") => measured = true,
            Expr::Call(name, _) => {
                safe &= matches!(
                    name.as_str(),
                    "abort"
                        | "auth"
                        | "auth user"
                        | "back"
                        | "compact"
                        | "gate allows"
                        | "gate authorize"
                        | "request"
                        | "response"
                        | "route"
                        | "session"
                        | crate::form_request::ONLY
                        | crate::form_request::EXCEPT
                        | "now"
                );
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } => {
                safe &= matches!(
                    (class.trim_start_matches('\\'), method.as_str()),
                    (
                        "Illuminate\\Support\\Facades\\Auth",
                        "attempt" | "login" | "logout"
                    ) | ("Illuminate\\Support\\Facades\\Redirect", "route" | "to")
                        | ("Illuminate\\Support\\Facades\\Hash", "make" | "check")
                        | ("Illuminate\\Support\\Facades\\Gate", "authorize")
                        | ("Illuminate\\Validation\\Rule", "unique" | "enum")
                        | (
                            "Illuminate\\Validation\\ValidationException",
                            "withMessages"
                        )
                ) || (method == "collection" && class.ends_with("Resource"))
                    || (method == "cases" && args.is_empty());
            }
            Expr::New { class, .. } if class.ends_with("Resource") => measured = true,
            Expr::New { .. } | Expr::VarCall(..) | Expr::VarStaticCall { .. } => safe = false,
            _ => (),
        });
    }
    safe && (measured
        || !f
            .params
            .iter()
            .any(|p| p.hint.as_deref().is_some_and(known)))
        && writes <= 1
        && f.params.iter().all(|param| {
            param
                .hint
                .as_ref()
                .is_none_or(|class| !app.kept_models.contains_key(class))
        })
}

/// Reject the whole action, including any guard prefix, before the first effect.
pub(crate) fn unmeasured(f: &crate::php::FunctionLike, app: &crate::body::AppCtx<'_>) -> String {
    use crate::php::{self, Expr};
    let model =
        |class: &str| app.kept_models.contains_key(class) || app.structs.contains_key(class);
    let mut operation = None;
    for stmt in &f.body {
        php::visit_stmt(stmt, &mut |e| match e {
            Expr::StaticCall { class, method, .. }
                if model(class)
                    || matches!(class.as_str(), "DB" | "Illuminate\\Support\\Facades\\DB") =>
            {
                operation.get_or_insert_with(|| format!("query {method}"));
            }
            Expr::New { class, .. } if model(class) => {
                operation.get_or_insert_with(|| "model construction".to_owned());
            }
            _ => {}
        });
    }
    operation.unwrap_or_else(|| {
        if f.params
            .iter()
            .any(|p| p.hint.as_deref().is_some_and(model))
        {
            "route model binding".to_owned()
        } else {
            nested_query(f).unwrap_or_else(|| "action".to_owned())
        }
    })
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
    fn nested_policy_checks_cannot_hide_queries() {
        let file = crate::php::parse(
            br#"<?php
class PostPolicy {
    public function update(User $user, Post $post) { return $user->id === $post->user_id; }
    public function destroy(User $user) { return $user->docs()->count() > 0; }
    public function restore(User $user) { return Post::where('id', 1)->exists(); }
}"#,
        );
        let policy = file.class("PostPolicy").unwrap();
        assert!(nested_query(policy.method("update").unwrap()).is_none());
        for name in ["destroy", "restore"] {
            assert!(nested_query(policy.method(name).unwrap()).is_some());
        }
    }

    #[test]
    fn only_the_stored_path_can_be_written_to_the_authenticated_model() {
        use crate::php::Stmt;
        let file = crate::php::parse(
            br#"<?php
class Upload {
    function save($request) {
        $path = $request->file('image')->store('images', 'public');
        $user->update(['photo' => $path]);
        $user->update(['photo' => $input]);
        $user->update(['name' => $path, 'active' => true]);
        $user->posts()->update(['photo' => $path]);
    }
}"#,
        );
        let body = &file.class("Upload").unwrap().method("save").unwrap().body;
        assert_eq!(body.len(), 5);
        let mut prefix = vec![body[0].clone()];
        use crate::php::{AssignOp, Expr};
        prefix.push(Stmt::Expr(
            0,
            Expr::Assign {
                op: AssignOp::Assign,
                target: Box::new(Expr::Var("user".into())),
                value: Box::new(Expr::Call("auth user".into(), vec![])),
            },
        ));
        for (index, stmt) in body[1..].iter().enumerate() {
            let Stmt::Expr(_, call) = stmt else { panic!() };
            assert!(!stored_path_update(&prefix[..1], call, Some("user")));
            assert_eq!(stored_path_update(&prefix, call, Some("user")), index == 0);
        }
    }

    #[test]
    fn validated_text_lookups_require_the_same_field_and_null_fallback() {
        use crate::php::Stmt;
        let file = crate::php::parse(
            br#"<?php
class Lookup {
    function get($request) {
        $request->validate(['email' => 'required|email']);
        return $request->email;
    }
}"#,
        );
        let mut f = file.class("Lookup").unwrap().method("get").unwrap().clone();
        crate::inputs::name_validated(&mut f.body);
        crate::form_request::read_fields(&mut f, &[]);
        let Stmt::Return(_, Some(expr)) = &f.body[1] else {
            panic!()
        };
        assert!(validated_text_key(&f.body[..1], expr, "email"));
        assert!(!validated_text_key(&f.body[..1], expr, "name"));
        assert!(!validated_text_key(&[], expr, "email"));
        assert!(!crate::form_request::validated_text(
            &f.body[..1],
            "other",
            "email"
        ));
        let mut twice = f.body[..1].to_vec();
        twice.push(twice[0].clone());
        assert!(!validated_text_key(&twice, expr, "email"));
    }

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
