//! Models (`ir::Model`) as Laravel Go model structs, and the base migration (`ir::Migration`)
//! as the live schema's DDL.
//!
//! A model is a struct with an `ID` field and `db:"column"` tags (Laravel Go `model/model.go:
//! 240-285`, `db/scan.go:22-80`), `TableName()`, relations as `model:"..."` fields
//! (`model/model.go:26-92`) and `PHPArray()`, Eloquent's toArray(): the attributes in column
//! order without `$hidden`, dates as Carbon prints them, then the relations it loaded, in the
//! order it loaded them.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use cognate_gen::ir::{App, Driver, Field, FieldType, Model, Relation, RelationKind};
use cognate_gen::names;
use cognate_gen::schema::{Column, Table};

use crate::golang::{self, quote};

use super::handlers::model_field;

/// The relations the app counts (`withCount()`), each with a field of its own.
pub(super) fn counted(m: &Model) -> impl Iterator<Item = &Relation> {
    m.relations
        .iter()
        .filter(|r| r.counted && loadable(r) && r.kind == RelationKind::HasMany)
}

/// `PostsCount`.
fn count_field(r: &Relation) -> String {
    format!("{}Count", golang::pascal(&r.field))
}

/// Whether the Go target loads a relation by its name (`php.Load`): belongs-to, has-one and
/// has-many with the keys PHP joins on, and many-to-many, unordered. A many-to-many relation
/// whose `pivot` the model can't show is a gap where its JSON is made (`T::pivots_shown`).
pub(super) fn loadable(r: &Relation) -> bool {
    viewable(r) && r.order.is_empty()
}

/// A belongs-to, has-one or has-many relation with the keys PHP joins on.
fn keyed(r: &Relation) -> bool {
    matches!(
        r.kind,
        RelationKind::BelongsTo | RelationKind::HasOne | RelationKind::HasMany
    ) && r.keys.is_some()
}

/// Whether the model has a field for a relation: those with their keys, in their definition's
/// order when they are loaded with it, and many-to-many. Morphs aren't rendered yet.
pub(super) fn viewable(r: &Relation) -> bool {
    keyed(r) || r.kind == RelationKind::BelongsToMany && r.order.is_empty()
}

/// A many-to-many relation's join table, and its columns of this model's key and the related one.
fn join_table(m: &Model, r: &Relation) -> (String, String, String) {
    let (own, other) = (names::snake(&m.name), names::snake(&r.target));
    let mut pair = [own.clone(), other.clone()];
    pair.sort();
    let arg = |key: &str, default: String| {
        let given = r.args.iter().find(|(k, _)| k == key);
        given.map_or(default, |(_, v)| v.clone())
    };
    (
        arg("table", pair.join("_")),
        arg("foreign_join_key", format!("{own}_id")),
        arg("related_join_key", format!("{other}_id")),
    )
}

/// A getter for the root relation names retained by PHPLoaded, including
/// relations loaded as nil or an empty slice. Fields and methods share a
/// namespace in Go, so the handler and the model must choose the same name.
pub(super) fn loaded_relations_method(m: &Model) -> Option<String> {
    if !m.relations.iter().any(viewable) {
        return None;
    }
    let mut taken = m
        .fields
        .iter()
        .map(|f| model_field(m, &f.name))
        .chain(
            m.relations
                .iter()
                .filter(|r| viewable(r))
                .map(|r| golang::pascal(&r.field)),
        )
        .collect();
    Some(golang::unique("PHPLoadedRelations".to_owned(), &mut taken))
}

/// The Go type of a column, pointer when nullable.
pub(super) fn field_type(t: &FieldType, nullable: bool) -> (String, bool) {
    let (base, time) = match t {
        FieldType::I16 | FieldType::I32 | FieldType::I64 => ("int64", false),
        FieldType::F32 | FieldType::F64 => ("float64", false),
        FieldType::Bool => ("bool", false),
        FieldType::Bytes => ("[]byte", false),
        FieldType::Timestamp | FieldType::DateTime | FieldType::Date => ("time.Time", true),
        // Text and what PHP holds as text: decimals, UUIDs, JSON (decoded for toArray),
        // times of day, addresses, hashes, enums' and morphs' stored values.
        _ => ("string", false),
    };
    if nullable && base != "[]byte" {
        (format!("*{base}"), time)
    } else {
        (base.to_owned(), time)
    }
}

/// A column's value in toArray(), from the model's field `value`: a JSON column decoded, an enum
/// column's text checked against the enum's cases.
pub(super) fn shown(app: &App, f: &Field, value: String) -> String {
    match &f.ty {
        FieldType::Json if f.nullable => format!("php.JSONColumnPtr({value})"),
        FieldType::Json => format!("php.JSONColumn({value})"),
        FieldType::Enum(name) => match app.enums.iter().find(|e| &e.name == name) {
            Some(e) => {
                let read = if f.nullable {
                    "EnumColumnPtr"
                } else {
                    "EnumColumn"
                };
                let cases: Vec<String> = e.variants.iter().map(|(_, v)| quote(v)).collect();
                format!(
                    "php.{read}({value}, {}, {})",
                    quote(&e.php_class),
                    cases.join(", ")
                )
            }
            None => value,
        },
        _ => value,
    }
}

/// The session guard passes the identifier back to Find as text. Keep the
/// bootstrap's guard selection and the model's method set in agreement.
pub(super) fn auth_key(m: &Model) -> Result<&Field, &'static str> {
    if !m.authenticatable {
        return Err("the model has no session guard");
    }
    let mut keys = m.fields.iter().filter(|f| f.key || f.name == "id");
    let key = keys.next().ok_or("the user model has no key field")?;
    if keys.next().is_some() {
        return Err("both an id column and an explicit user key require a guard decision");
    }
    if key.nullable
        || !matches!(
            key.ty,
            FieldType::I16 | FieldType::I32 | FieldType::I64 | FieldType::Text | FieldType::Uuid
        )
    {
        return Err("the user key must be a non-null integer or text identifier");
    }
    let methods = ["AuthIdentifier", "AuthPassword", "AuthRememberToken"];
    let conflicts = |name: String| methods.contains(&name.as_str());
    if m.fields.iter().any(|f| conflicts(model_field(m, &f.name)))
        || m.relations
            .iter()
            .any(|r| viewable(r) && conflicts(golang::pascal(&r.field)))
    {
        return Err("a user field conflicts with an authentication method");
    }
    Ok(key)
}

fn auth_methods(m: &Model, imports: &mut BTreeSet<String>) -> String {
    let Ok(key) = auth_key(m) else {
        return String::new();
    };
    let field = model_field(m, &key.name);
    let identifier = match key.ty {
        FieldType::I16 | FieldType::I32 | FieldType::I64 => {
            imports.insert("strconv".to_owned());
            format!("strconv.FormatInt(m.{field}, 10)")
        }
        _ => format!("m.{field}"),
    };
    let token = if m
        .fields
        .iter()
        .any(|f| f.name == "remember_token" && f.nullable)
    {
        "\tif m.RememberToken == nil {\n\t\treturn \"\"\n\t}\n\treturn *m.RememberToken"
    } else {
        "\treturn m.RememberToken"
    };
    format!(
        "// AuthIdentifier is the key the session guard passes to Find.\nfunc (m {name}) AuthIdentifier() string {{\n\treturn {identifier}\n}}\n\n\
         // AuthPassword returns the stored password hash.\nfunc (m {name}) AuthPassword() string {{\n\treturn m.Password\n}}\n\n\
         // AuthRememberToken returns the stored token or an empty string.\nfunc (m {name}) AuthRememberToken() string {{\n{token}\n}}\n\n",
        name = m.name
    )
}

/// Whether `column` is a MySQL FLOAT, which PHP reads as the double its six digits spell.
fn four_bytes(app: &App, m: &Model, column: &str) -> bool {
    app.migration
        .tables
        .iter()
        .find(|t| t.name == m.table)
        .and_then(|t| t.columns.iter().find(|c| c.name == column))
        .is_some_and(|c| c.ty.starts_with("float"))
}

/// SQLite gives tinyint(1) integer affinity, but also accepts text, blobs and reals.
/// Scan separately so database/sql cannot coerce or reject a value before PHP reads it. On
/// MySQL that is a `boolean` cast of an integer column: database/sql takes no 2 for a bool.
pub(super) fn tiny_slot(app: &App, m: &Model, f: &Field) -> Option<String> {
    let mysql = app.driver == Driver::MySql && f.ty == FieldType::Bool;
    let sqlite = app.driver == Driver::Sqlite && matches!(f.ty, FieldType::I64 | FieldType::Bool);
    if f.key || !(mysql || sqlite) {
        return None;
    }
    let name = f.column.as_deref().unwrap_or(&f.name);
    let column = app
        .migration
        .tables
        .iter()
        .find(|t| t.name == m.table)?
        .columns
        .iter()
        .find(|c| c.name == name)?;
    (mysql || column.ty.trim().eq_ignore_ascii_case("tinyint(1)"))
        .then(|| format!("CognateTiny_{}", model_field(m, &f.name)))
}

/// One model's file.
pub(super) fn model(header: &str, app: &App, m: &Model) -> String {
    let mut imports = BTreeSet::new();
    imports.insert("app/php".to_owned());
    let mut rows: Vec<Vec<String>> = Vec::new();
    for f in &m.fields {
        let (ty, time) = field_type(&f.ty, f.nullable);
        if time {
            imports.insert("time".to_owned());
        }
        let column = f.column.clone().unwrap_or_else(|| f.name.clone());
        let options = if f.has_default && model_field(m, &f.name) != "ID" {
            ",default"
        } else {
            ""
        };
        if let Some(slot) = tiny_slot(app, m, f) {
            let field = model_field(m, &f.name);
            let kind = if f.ty == FieldType::Bool {
                "sqlite_tiny_bool"
            } else {
                "sqlite_tiny_int"
            };
            rows.push(vec![field.clone(), ty, "`db:\"-\"`".to_owned()]);
            rows.push(vec![
                slot,
                "php.SQLiteTiny".to_owned(),
                format!(
                    "`db:\"{column}{options}\" json:\"-\" tiny:\"{field}\" cognate:\"{kind}\"`"
                ),
            ]);
            continue;
        }
        let cast =
            if app.driver == Driver::Sqlite && matches!(f.ty, FieldType::F32 | FieldType::F64) {
                match f.cast.as_deref().map(str::to_ascii_lowercase).as_deref() {
                    Some("float" | "real" | "double") => " cognate:\"sqlite_float\"",
                    None => " cognate:\"sqlite_float_raw\"",
                    _ => "",
                }
            } else if app.driver == Driver::MySql && four_bytes(app, m, &column) {
                " cognate:\"mysql_float\""
            } else {
                ""
            };
        rows.push(vec![
            model_field(m, &f.name),
            ty,
            format!("`db:\"{column}{options}\"{cast}`"),
        ]);
    }
    for r in &m.relations {
        if r.kind == RelationKind::BelongsToMany && viewable(r) {
            let (table, own, other) = join_table(m, r);
            rows.push(vec![
                golang::pascal(&r.field),
                format!("[]{}", r.target),
                format!(
                    "`model:\"belongs_to_many,table={table},parent_column={own},related_column={other}\"`"
                ),
            ]);
            continue;
        }
        if !viewable(r) {
            continue;
        }
        let Some((a, b)) = &r.keys else { continue };
        let (kind, ty, keys) = match r.kind {
            RelationKind::BelongsTo => (
                "belongs_to",
                format!("*{}", r.target),
                format!("foreign_key={a},owner_key={b}"),
            ),
            RelationKind::HasOne => (
                "has_one",
                format!("*{}", r.target),
                format!("foreign_key={a},local_key={b}"),
            ),
            _ => (
                "has_many",
                format!("[]{}", r.target),
                format!("foreign_key={a},local_key={b}"),
            ),
        };
        rows.push(vec![
            golang::pascal(&r.field),
            ty,
            format!("`model:\"{kind},{keys}\"`"),
        ]);
    }
    for r in counted(m) {
        rows.push(vec![
            count_field(r),
            "*int".to_owned(),
            // laravel-go takes the relation from the field's name.
            "`model:\"count\"`".to_owned(),
        ]);
    }
    rows.push(vec!["cognate_goLoaded".to_owned(), "[]string".to_owned()]);
    imports.insert("slices".to_owned());
    let auth = auth_methods(m, &mut imports);

    let mut s = format!("{header}\npackage models\n\n");
    s.push_str(&golang::imports(&imports));
    s.push('\n');
    let mut doc = format!("{} is `{}` (table `{}`).", m.name, m.class, m.table);
    for n in &m.notes {
        let _ = write!(doc, "\n\n{n}");
    }
    for r in &m.relations {
        if !viewable(r) {
            let _ = write!(
                doc,
                "\n\ncognate-go: PHP's `{}()` ({:?}) isn't a field yet: the Laravel Go target loads belongs-to, has-one, has-many and many-to-many relations.",
                r.php_name, r.kind
            );
        }
    }
    s.push_str(&golang::comment(&doc, ""));
    let _ = writeln!(s, "type {} struct {{", m.name);
    s.push_str(&golang::align(&rows, "\t"));
    s.push_str("}\n\n");
    let _ = writeln!(
        s,
        "// TableName is the model's table.\nfunc ({}) TableName() string {{\n\treturn {}\n}}\n",
        m.name,
        quote(&m.table)
    );
    s.push_str(&auth);
    let _ = writeln!(
        s,
        "// PHPLoaded records relations as loaded, in the order PHP loads them.\nfunc (m *{}) PHPLoaded(relations ...string) {{\n\tfor _, name := range relations {{\n\t\tif !slices.Contains(m.cognate_goLoaded, name) {{\n\t\t\tm.cognate_goLoaded = append(m.cognate_goLoaded, name)\n\t\t}}\n\t}}\n}}\n",
        m.name
    );
    if let Some(method) = loaded_relations_method(m) {
        let _ = writeln!(
            s,
            "// {method} returns the top-level relation names to load again on refresh.\nfunc (m *{}) {method}() []string {{\n\treturn slices.Clone(m.cognate_goLoaded)\n}}\n",
            m.name
        );
    }
    let _ = writeln!(
        s,
        "// PHPArray is Eloquent's toArray(): the attributes without `$hidden`, then the loaded\n// relations.\nfunc (m {}) PHPArray() php.Object {{\n\tout := php.Object{{}}",
        m.name
    );
    for f in &m.fields {
        if f.hidden {
            continue;
        }
        let column = f.column.clone().unwrap_or_else(|| f.name.clone());
        let value = format!("m.{}", model_field(m, &f.name));
        let value = shown(app, f, value);
        let value = match tiny_slot(app, m, f) {
            Some(slot) => format!("m.{slot}.JSON({value})"),
            None => value,
        };
        let _ = writeln!(
            s,
            "\tout = append(out, php.Pair{{Key: {}, Value: {value}}})",
            quote(&column)
        );
    }
    for r in counted(m) {
        let _ = writeln!(
            s,
            "\tif m.{0} != nil {{\n\t\tout = append(out, php.Pair{{Key: {1}, Value: int64(*m.{0})}})\n\t}}",
            count_field(r),
            quote(&format!("{}_count", r.php_name))
        );
    }
    let loaded: Vec<&Relation> = m.relations.iter().filter(|r| viewable(r)).collect();
    if !loaded.is_empty() {
        s.push_str("\tfor _, name := range m.cognate_goLoaded {\n\t\tswitch name {\n");
        for r in &loaded {
            let key = snake(&r.php_name);
            let field = golang::pascal(&r.field);
            let pivot = r
                .pivot
                .as_ref()
                .filter(|p| cognate_gen::body::pivot::plain(p));
            let column_field = |m: &Model, column: &str| {
                let f = m
                    .fields
                    .iter()
                    .find(|f| f.column.as_ref().unwrap_or(&f.name) == column)?;
                Some(model_field(m, &f.name))
            };
            let target = app.models.iter().find(|x| x.name == r.target);
            let value = if let Some(p) = pivot
                && let (Some(own), Some(related)) = (
                    column_field(m, &p.own_key),
                    target.and_then(|t| column_field(t, &p.related_key)),
                ) {
                format!(
                    "php.PivotList(m.{field}, {}, func(v {}) (php.Object, int) {{\n\t\t\t\treturn php.Object{{{{Key: {}, Value: m.{own}}}, {{Key: {}, Value: v.{related}}}}}, len(v.cognate_goLoaded)\n\t\t\t}})",
                    quote(&p.accessor),
                    r.target,
                    quote(&p.own),
                    quote(&p.related),
                )
            } else if matches!(r.kind, RelationKind::HasMany | RelationKind::BelongsToMany) {
                format!("php.List(m.{field})")
            } else {
                format!("m.{field}")
            };
            let _ = writeln!(
                s,
                "\t\tcase {}:\n\t\t\tout = append(out, php.Pair{{Key: {}, Value: {value}}})",
                quote(&r.field),
                quote(&key)
            );
        }
        s.push_str("\t\t}\n\t}\n");
    }
    s.push_str("\n\treturn out\n}\n");
    s
}

/// Eloquent's snake_case of a relation's name, the key toArray() gives it.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// `models/models.go`: the package doc and the list Laravel Go needs for polymorphic
/// relations (none yet).
pub(super) fn package_doc(header: &str, app: &App) -> String {
    let mut s = format!(
        "{header}\n// Package models holds the PHP app's models, one file each, as Laravel Go models.\npackage models\n"
    );
    let _ = app;
    s.push('\n');
    s.push_str("// Morphs lists the models a polymorphic relation may point at (laravel.Options.Morphs).\nvar Morphs = []any{}\n");
    s
}

// ---------------------------------------------------------------------------------------------
// The base migration
// ---------------------------------------------------------------------------------------------

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A column's DDL from the live schema's type text.
fn column_ddl(driver: Driver, t: &Table, c: &Column) -> String {
    let single_pk = t.primary_key.len() == 1 && t.primary_key[0] == c.name;
    let mut ty = c.ty.clone();
    if c.auto_increment && driver == Driver::Postgres {
        ty = match c.ty.to_ascii_lowercase().as_str() {
            "smallint" | "int2" => "smallserial".to_owned(),
            "integer" | "int" | "int4" => "serial".to_owned(),
            _ => "bigserial".to_owned(),
        };
    }
    let mut s = format!("{} {}", ident(&c.name), ty);
    if single_pk {
        s.push_str(" primary key");
        if c.auto_increment && driver == Driver::Sqlite {
            s.push_str(" autoincrement");
        }
    }
    if !c.nullable {
        s.push_str(" not null");
    }
    if let Some(d) = &c.default
        && !(c.auto_increment && driver == Driver::Postgres)
    {
        let _ = write!(s, " default {d}");
    }
    s
}

/// The statements that create the default schema's tables, indexes and foreign keys, in the
/// live schema's own types (Laravel Go's schema builder writes `timestamp(6)` where PHP's
/// writes `timestamp(0)`, `db/schema_grammar.go:690-693`).
fn ddl(app: &App) -> Vec<String> {
    if let Some(mysql) = &app.migration.mysql {
        return mysql.statements.clone();
    }
    let driver = app.driver;
    let mut out = Vec::new();
    let mut after = Vec::new();
    for t in &app.migration.tables {
        let mut parts: Vec<String> = t
            .columns
            .iter()
            .filter(|c| !c.generated)
            .map(|c| column_ddl(driver, t, c))
            .collect();
        if t.primary_key.len() > 1 {
            parts.push(format!(
                "primary key ({})",
                t.primary_key
                    .iter()
                    .map(|c| ident(c))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for fk in &t.foreign_keys {
            let clause = format!(
                "foreign key ({}) references {} ({}) on delete {} on update {}",
                fk.columns
                    .iter()
                    .map(|c| ident(c))
                    .collect::<Vec<_>>()
                    .join(", "),
                ident(&fk.foreign_table),
                fk.foreign_columns
                    .iter()
                    .map(|c| ident(c))
                    .collect::<Vec<_>>()
                    .join(", "),
                fk.on_delete,
                fk.on_update
            );
            match driver {
                Driver::MySql => unreachable!("MySQL uses the shared base migration"),
                Driver::Sqlite => parts.push(clause),
                Driver::Postgres => after.push(format!(
                    "alter table {} add constraint {} {clause}",
                    ident(&t.name),
                    ident(&fk.name)
                )),
            }
        }
        out.push(format!(
            "create table {} ({})",
            ident(&t.name),
            parts.join(", ")
        ));
        for i in &t.indexes {
            if i.primary || i.partial || i.expression {
                continue;
            }
            out.push(format!(
                "create {}index {} on {} ({})",
                if i.unique { "unique " } else { "" },
                ident(&i.name),
                ident(&t.name),
                i.columns
                    .iter()
                    .map(|c| ident(c))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    out.extend(after);
    out
}

/// `database/migrations/migrations.go`: the base migration, and `All` for the bootstrap.
pub(super) fn migration(header: &str, app: &App, queue: bool, sessions: bool) -> String {
    let mut s = format!(
        "{header}\n// Package migrations holds the base migration: every table, index and foreign key of the\n// database the PHP app runs on, read from the live schema (not from the PHP migrations). On the\n// database the PHP app already uses it finds them, and changes nothing (php/tables.go).\npackage migrations\n\n"
    );
    s.push_str("import (\n\t\"context\"\n\n\t\"app/php\"\n\t\"go.laravel.com/db\"\n");
    s.push_str(")\n\n");
    s.push_str("// All lists the app's migrations (laravel.Options.Migrations).\nvar All = []db.Migration{\n\t{Name: \"0001_01_01_000000_cognate_go_base_schema\", Run: baseSchema},\n");
    if queue {
        s.push_str("\t// The tables of this app's own `database` queue (php.QueueConfigured). Run it on the database\n\t// the PHP app already uses too: PHP's `jobs` and `failed_jobs` stay as they are.\n\t{Name: \"0001_01_01_000001_cognate_go_queue_tables\", Run: php.CreateQueueTables},\n\t// The tables of this app's own cache, with CACHE_STORE=database (php/stores.go).\n\t{Name: \"0001_01_01_000002_cognate_go_cache_tables\", Run: php.CreateCacheTables},\n");
    }
    if sessions {
        s.push_str("\t// The table of this app's own sessions, with SESSION_DRIVER=database (php/stores.go).\n\t{Name: \"0001_01_01_000003_cognate_go_sessions_table\", Run: php.CreateSessionsTable},\n");
    }
    s.push_str("}\n\n// Tables are the tables baseSchema creates.\nvar Tables = []string{");
    for t in &app.migration.tables {
        let _ = write!(s, "\n\t{},", quote(&t.name));
    }
    s.push_str(if app.migration.tables.is_empty() {
        "}\n\n"
    } else {
        "\n}\n\n"
    });
    for (t, why) in &app.migration.skipped {
        let _ = writeln!(s, "// cognate-go: `{t}` left out: {why}");
    }
    for t in &app.migration.tables {
        for c in t.columns.iter().filter(|c| c.generated) {
            let _ = writeln!(
                s,
                "// cognate-go: `{}.{}` is a generated column: left out",
                t.name, c.name
            );
        }
        for i in t.indexes.iter().filter(|i| i.partial || i.expression) {
            let _ = writeln!(
                s,
                "// cognate-go: index `{}` (partial or on an expression): left out",
                i.name
            );
        }
    }
    for v in &app.migration.views {
        let _ = writeln!(s, "// cognate-go: view `{}`: left out", v.name);
    }
    let statements = ddl(app);
    if statements.is_empty() {
        s.push_str(
            "func baseSchema(ctx context.Context) error {\n\tif there, err := php.TablesThere(ctx, Tables); err != nil || there {\n\t\treturn err\n\t}\n\tfor _, statement := range []string{",
        );
    } else {
        s.push_str(
            "func baseSchema(ctx context.Context) error {\n\tif there, err := php.TablesThere(ctx, Tables); err != nil || there {\n\t\treturn err\n\t}\n\tfor _, statement := range []string{\n",
        );
    }
    for stmt in statements {
        let _ = writeln!(s, "\t\t{},", quote(&stmt));
    }
    s.push_str(if s.ends_with('{') { "} {\n" } else { "\t} {\n" });
    s.push_str("\t\tif _, err := db.Exec(ctx, statement); err != nil {\n\t\t\treturn err\n\t\t}\n\t}\n\n\treturn nil\n}\n");
    s
}
