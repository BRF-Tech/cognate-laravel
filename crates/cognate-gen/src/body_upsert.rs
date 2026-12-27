//! Eloquent's find-or-create family and row locks (generators v0.10): `firstOrCreate()`,
//! `updateOrCreate()` and `firstOrNew()` on a model, a query or a relation, with the model events
//! PHP fires on each path, and `lock()`.
//!
//! Laravel 13.45 `Eloquent\Builder` (and `Relations\HasOneOrMany`, which also sets the foreign
//! key of what it creates):
//!
//! - `firstOrCreate($attributes, $values)`: `where($attributes)->first()`, else `createOrFirst()`:
//!   `create(array_merge($attributes, $values))`, in a savepoint inside a transaction, and a unique
//!   violation finds the row instead. The events fire only when it creates: `saving`, `creating`,
//!   the insert, `created`, `saved`.
//! - `updateOrCreate($attributes, $values)`: `firstOrCreate()`, then, when it found the row,
//!   `fill($values)->save()`: `saving`; when a value differs from the row's
//!   (`originalIsEquivalent`), `updating`, the update with `updated_at`, `updated`; then `saved`.
//! - `firstOrNew($attributes, $values)`: the found row, or a new model of
//!   `array_merge($attributes, $values)` that isn't saved. Nothing fires until `save()`, which
//!   inserts a new model (`saving`, `creating`, the insert, `created`, `saved`) and updates a found
//!   one as above.
//!
//! The find-or-create runs on laravel-rust 0.1.5's `first_or_create` (`src/model/write.rs`:
//! `insert_or_first` takes a savepoint inside a transaction and reads the row on a unique
//! violation, as `createOrFirst` does). The observers the app registers run where PHP fires the
//! events; an observer method that runs before the query (`saving`, `creating`, `updating`) can
//! change or stop the write and stays a gap.

use super::app::{AppE, AppQuery, AppS, ColTy};
use super::tx::WriteKind;
use super::writes::Write;
use super::{E, S, T, Ty};
use crate::ir::{self, FieldType};
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

/// The variable an upsert's model is bound to inside its block, for the observer calls.
pub const UPSERTED: &str = "cognate_upserted";

/// How a written value is compared with the attribute it replaces (Eloquent's
/// `originalIsEquivalent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    /// Integers, text, and booleans PHP reads from PostgreSQL: `===`.
    Eq,
    /// A `boolean` cast on a column of numbers: `(bool)` of both, so the row may hold 2 for `true`.
    Bool,
    /// An `array`/`json` cast: `fromJson($attribute) === fromJson($original)`, the decoded arrays
    /// with their keys in order (`crate::php::json_identical`).
    Json,
    /// The same on a nullable column (`Option<serde_json::Value>`).
    JsonOpt,
    /// A date attribute: `fromDateTime($attribute) === fromDateTime($original)`, the
    /// `Y-m-d H:i:s` text of both, so their whole seconds (`crate::php::time_changed`).
    Time,
    /// The same on a nullable column (`Option<Timestamp>`): null equals only null.
    TimeOpt,
    /// A float cast: the numbers differ by less than four times PHP's `PHP_FLOAT_EPSILON`.
    Float,
    /// A float without a cast: the text of both, which has fourteen digits.
    FloatText,
    /// The text of what the request sent, before the column's conversion, and of the attribute
    /// ([`super::number::sent_value`]).
    Sent,
}

impl Cmp {
    /// Whether the model shows the value it was given even when the row keeps its own: a time
    /// without the row's fraction. Eloquent sets the attributes before it looks for changes.
    pub fn shown(self) -> bool {
        matches!(
            self,
            Self::Time | Self::TimeOpt | Self::Float | Self::FloatText | Self::Sent
        )
    }
}

/// `firstOrCreate()` / `updateOrCreate()`: a block whose value is the model (and whether the call
/// created it, when the body reads `wasRecentlyCreated`).
#[derive(Debug, Clone, PartialEq)]
pub struct Upsert {
    /// `updateOrCreate()`: a found row is filled with `values` and saved.
    pub update: bool,
    /// The default SoftDeletingScope belongs to both lookups, never the insert.
    pub live_only: bool,
    pub model: String,
    /// A named connection (a model pinned to one).
    pub connection: Option<String>,
    /// `$attributes` and a relation's foreign key: the find's equalities, which the create starts
    /// from.
    pub find: Vec<(String, E)>,
    /// `$values`: they replace the find's in the create, and fill a found row.
    pub values: Vec<(String, E)>,
    /// How each value is compared with the found row's (`update` only).
    pub compare: Vec<Cmp>,
    /// The create's timestamps.
    pub stamps: Vec<(String, E)>,
    /// The `updated_at` an update writes.
    pub touch: Option<E>,
    /// Observer calls on [`UPSERTED`]: `created` ones after the insert, `updated` ones after an
    /// update that changed a value, `saved` ones after either.
    pub on_created: Vec<E>,
    pub on_updated: Vec<E>,
    pub on_saved: Vec<E>,
    /// The value is `(model, created)`.
    pub with_created: bool,
    /// The binding of the model a find gave or the create left is written (an update, or an
    /// observer after it that takes it `&mut`; the create's own observers write its own).
    pub mutable: bool,
    /// The raw attributes the create leaves (`getAttributes()`), bound as `cognate_attributes`
    /// before the `created` observers when one reads them (v0.11).
    pub created_raw: Option<super::RawAttrs>,
    /// What PHP's model holds when it is created (`body_created.rs`).
    pub held: Option<super::created::Held>,
    /// What the update of a found row changed (`getChanges()`), bound as `cognate_changes` before
    /// the `updated` observers when one reads them (v0.12, `body_changes.rs`).
    pub changes: Option<E>,
    /// The `saving` / `creating` observer calls on the new model (`cognate_draft`), run when the
    /// find finds nothing, before the insert (v0.12, `body_hooks.rs`).
    pub before: Vec<E>,
    /// The new model's fields the arrays don't give (and its relation fields), at their defaults.
    pub draft_defaults: Vec<String>,
}

/// `$m = ..->firstOrNew([..], [..])`: the found row, or a model built in memory and not saved.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftNew {
    pub var: String,
    pub model: String,
    /// The find: a query that ends in `first()`.
    pub query: E,
    /// The new model's attributes: the arrays, then a relation's foreign key.
    pub given: Vec<(String, E)>,
    /// The struct's other fields and its relation fields, left at their defaults.
    pub defaults: Vec<String>,
    /// The fields whose value before the code's changes `save()` compares.
    pub snapshots: Vec<String>,
}

/// `save()` of a model `firstOrNew()` gave.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftSave {
    pub var: String,
    pub model: String,
    pub connection: Option<String>,
    /// Inserted on the new path: the attributes `firstOrNew()` gave.
    pub given: Vec<String>,
    /// Inserted on the new path when the code set them.
    pub flagged: Vec<String>,
    /// The JSON fields of both: the saved model keeps them as given.
    pub json: Vec<String>,
    /// Compared on the found path (the fields the code set), and how.
    pub compare: Vec<(String, Cmp)>,
    /// The insert's timestamps.
    pub stamps: Vec<(String, E)>,
    /// The `updated_at` an update writes.
    pub touch: Option<E>,
    pub on_created: Vec<E>,
    pub on_updated: Vec<E>,
    pub on_saved: Vec<E>,
    /// `getAttributes()` of the inserted model, bound as `cognate_attributes` before the
    /// `created` observers when one reads it (v0.11).
    pub created_raw: Option<E>,
    /// What the update of a found row changed (`getChanges()`), as `Upsert`'s (v0.12).
    pub changes: Option<E>,
}

/// A variable `firstOrNew()` bound and not saved yet.
#[derive(Debug, Clone)]
pub struct DraftVar {
    pub model: String,
    /// The fields `firstOrNew()`'s arrays (and a relation's foreign key) gave.
    pub given: Vec<String>,
    /// The fields whose original value was kept (the ones `save()` can compare).
    pub snapshots: Vec<String>,
    /// The fields the code set since, in order.
    pub assigned: Vec<String>,
    /// The connection the find named: PHP's model keeps it, found or new.
    pub connection: Option<String>,
    /// How PHP's model holds each attribute (`getAttributes()`), in its order (v0.11): the
    /// arrays' keys, the relation's foreign key, then each attribute the code set first; `Err`
    /// once one can't be given.
    pub raw: Result<Vec<(String, String, &'static str)>, String>,
    /// How PHP holds each field the code set (`(field, kind)`), for `getChanges()` after the
    /// update of a found row (v0.12); `Err` once one can't be given.
    pub kinds: Result<Vec<(String, &'static str)>, String>,
    /// The block the variable was bound in.
    pub scope: u32,
}

/// The flag that tells whether a `firstOrNew()` model is in the database (`$m->exists`).
pub fn exists_flag(var: &str) -> String {
    format!("cognate_exists_{}", names::ident(var))
}

/// The flag that tells whether the code set a field of a `firstOrNew()` model.
pub fn set_flag(var: &str, field: &str) -> String {
    format!("cognate_set_{}_{field}", names::ident(var))
}

/// The value a field of a model had before the code's changes.
pub fn was(var: &str, field: &str) -> String {
    format!("cognate_was_{}_{field}", names::ident(var))
}

/// The column a field stands for.
fn column_of(f: &ir::Field) -> &str {
    f.column.as_deref().unwrap_or(&f.name)
}

/// A row lock PHP's grammar writes for `lock($value)`, as laravel-rust 0.1.5's builder writes it:
/// `lock_for_update()` / `shared_lock()` (`for update` / `for share`, `lock in share mode` on
/// MySQL), then `skip_locked()` or `no_wait()` (src/db/builder.rs:620-670, compiled in
/// src/db/builder/compile.rs:318-333; SQLite leaves the clause out, as Laravel's SQLiteGrammar
/// does). `None` for any other clause.
pub fn lock_clause(sql: &str) -> Option<&'static str> {
    let words: Vec<String> = sql
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    Some(match words.as_slice() {
        ["for", "update"] => ".lock_for_update()",
        ["for", "update", "skip", "locked"] => ".lock_for_update().skip_locked()",
        ["for", "update", "nowait"] => ".lock_for_update().no_wait()",
        ["for", "share"] => ".shared_lock()",
        ["for", "share", "skip", "locked"] => ".shared_lock().skip_locked()",
        ["for", "share", "nowait"] => ".shared_lock().no_wait()",
        _ => return None,
    })
}

/// Whether a translated call passes the model in `var` as `&mut` (the function writes it).
pub(crate) fn writes_var(e: &E, var: &str) -> bool {
    match e {
        E::App(a) => match &**a {
            AppE::Call { args, .. } => args.iter().any(|x| writes_var(x, var)),
            AppE::RefMut { var: v, .. } => v == var,
            _ => false,
        },
        _ => false,
    }
}

impl T<'_, '_> {
    /// How a value written to `field` is compared with the attribute it replaces, or why the
    /// change check isn't generated for it.
    pub(super) fn compare_of(&self, m: &ir::Model, field: &ir::Field) -> Result<Cmp, String> {
        let col = column_of(field);
        let cast = self.field_cast(m, col)?.map(|c| c.to_ascii_lowercase());
        match &field.ty {
            // A `hashed` column compares the hashes (the cast keeps a value it recognizes as a
            // hash, so only a new hash of plain text differs: Laravel 13
            // `HasAttributes::originalIsEquivalent`, `castAttribute()` leaves it as it is).
            FieldType::I16
            | FieldType::I32
            | FieldType::I64
            | FieldType::Text
            | FieldType::PasswordHash
            // The backing value of a case.
            | FieldType::Enum(_) => Ok(Cmp::Eq),
            FieldType::Bool => {
                // A cast compares `(bool)` of both; without one PHP compares the raw value the
                // driver returned (an integer on SQLite and MySQL, a boolean on PostgreSQL) with
                // the boolean the code set.
                let pg = self.ctx.app.is_some_and(|app| {
                    app.facts
                        .models
                        .iter()
                        .any(|x| x.class == m.class && x.connection.as_deref() == Some("pgsql"))
                });
                if pg {
                    Ok(Cmp::Eq)
                } else if matches!(cast.as_deref(), Some("bool" | "boolean")) {
                    Ok(Cmp::Bool)
                } else {
                    Err(format!(
                        "`{}::{col}` has no `boolean` cast: PHP compares the raw value the driver returned with the boolean the code set (`HasAttributes::originalIsEquivalent`)",
                        m.name
                    ))
                }
            }
            FieldType::Json if matches!(cast.as_deref(), Some("array" | "json")) => {
                Ok(if field.nullable {
                    Cmp::JsonOpt
                } else {
                    Cmp::Json
                })
            }
            FieldType::Timestamp | FieldType::DateTime => self.date_compare(m, field, col),
            // Both sides are the text the `decimal` cast makes, of the column's own scale.
            FieldType::Decimal
                if field.number.is_some()
                    && cast == field.number.map(|scale| format!("decimal:{scale}")) =>
            {
                Ok(Cmp::Eq)
            }
            FieldType::F64 if field.number.is_some() => match cast.as_deref() {
                None => Ok(Cmp::FloatText),
                Some("float" | "double" | "real") => Ok(Cmp::Float),
                Some(c) => Err(format!("`{}::{col}`: cast `{c}`", m.name)),
            },
            other => Err(format!(
                "`{}::{col}` ({other:?}{}): the change check `save()` runs isn't generated for this type yet",
                m.name,
                cast.map(|c| format!(", cast `{c}`")).unwrap_or_default()
            )),
        }
    }

    /// The change check of a date column. Eloquent compares a date attribute's `fromDateTime()`
    /// on both sides, the `Y-m-d H:i:s` text, so whole seconds (Laravel 13.45
    /// `HasAttributes::originalIsEquivalent`). A date attribute is a `datetime` or
    /// `immutable_datetime` cast, `created_at`/`updated_at` with timestamps on and `deleted_at`
    /// with `SoftDeletes`, and model:show reports each as such a cast
    /// (`ModelInspector::getCastsWithDates`: `getDates()` as `datetime`, then `getCasts()`). So
    /// the check is generated for the field's cast (`Field::cast`: model:show's, or for a column
    /// model:show didn't list the one the model's provable cast set gives, `getDates()`'
    /// timestamps and `SoftDeletes`' column included: `models::cast_set`), which the model's
    /// source, when it declares one, agrees with (`field_cast`, which `compare_of` reads first).
    /// Every other date column keeps the gap, naming why.
    fn date_compare(&self, m: &ir::Model, field: &ir::Field, col: &str) -> Result<Cmp, String> {
        let name = format!("`{}::{col}` ({:?}", m.name, field.ty);
        let Some(shown) = field.cast.as_deref() else {
            return Err(format!(
                "{name}): no date cast: without one PHP compares the value as it was set with the text the driver returned, so a date object is always written"
            ));
        };
        let cast = shown.to_ascii_lowercase();
        match cast.as_str() {
            "datetime" | "immutable_datetime" => Ok(if field.nullable {
                Cmp::TimeOpt
            } else {
                Cmp::Time
            }),
            "date" | "immutable_date" => Err(format!(
                "{name}, cast `{shown}`): Eloquent reads the cast as the start of its day, so the value the model read differs from the row; the change check isn't generated for it"
            )),
            "timestamp" => Err(format!(
                "{name}, cast `{shown}`): PHP compares the Unix timestamps; the change check isn't generated for it"
            )),
            c if c.contains(':') => Err(format!(
                "{name}, cast `{shown}`): a date cast with its own format; the change check isn't generated for it"
            )),
            _ => Err(format!(
                "{name}, cast `{shown}`): the change check `save()` runs isn't generated for this cast"
            )),
        }
    }

    /// Whether a value written to a column is compared as PHP compares it: the value is of the
    /// column's own type (no PDO binding of an array, no date text).
    pub(super) fn plain_write(e: &E) -> bool {
        Self::compared_write(e, Cmp::Eq)
    }

    /// [`Self::plain_write`] for a value compared by `cmp`. Text written to a date attribute
    /// (`Cmp::Time`) is compared too: Eloquent's `setAttribute()` stores `fromDateTime()` of it,
    /// the text `date_from_text` reads (Laravel 13.45 `HasAttributes::setAttribute`).
    pub(super) fn compared_write(e: &E, cmp: Cmp) -> bool {
        let date = matches!(cmp, Cmp::Time | Cmp::TimeOpt);
        if cmp == Cmp::FloatText && !Self::float_as_given(e) {
            return false;
        }
        match e {
            E::App(a) => match &**a {
                AppE::Column { value, .. } => !matches!(
                    &**value,
                    E::App(x) if matches!(&**x, AppE::Php { op, .. } if op.starts_with("bind_") || (op.contains("date_from_text") && !date))
                ),
                _ => true,
            },
            _ => true,
        }
    }

    /// A model class whose writes run a package's model events: it extends a model class of a
    /// package (not Laravel's own), whose `$dispatchesEvents` and traits PHP runs around every
    /// write. Returns the evidence.
    pub(super) fn package_model(&self, class: &str) -> Option<String> {
        let app = self.ctx.app?;
        let mut owner = class.to_owned();
        for _ in 0..8 {
            let (file, parsed) = app.facts.class(&owner)?;
            let c = parsed.class(&owner)?;
            let parent = c.extends.as_deref()?.trim_start_matches('\\').to_owned();
            if parent.starts_with("App\\") {
                owner = parent;
                continue;
            }
            if parent.starts_with("Illuminate\\") {
                return None;
            }
            // The package's own source, when the app's vendor holds it.
            let mut evidence = format!(
                "`{}` extends `{parent}` ({file}), a package's model: the package fires its own model events around the write",
                names::basename(class)
            );
            if let Some(rest) = parent.strip_prefix("Stancl\\Tenancy\\") {
                let path = format!("vendor/stancl/tenancy/src/{}.php", rest.replace('\\', "/"));
                if let Ok(text) = std::fs::read_to_string(app.facts.app_dir.join(&path))
                    && let Some(n) = text.lines().position(|l| l.contains("$dispatchesEvents"))
                {
                    evidence.push_str(&format!(" (`$dispatchesEvents`, {path}:{})", n + 1));
                }
                // What the app's providers run on `TenantCreated` (stancl's provider maps it to a
                // job pipeline that creates the tenant's database).
                let mut files = app.facts.php_files_in("app/Providers");
                files.sort();
                for file in files {
                    let Ok(text) = std::fs::read_to_string(app.facts.app_dir.join(&file)) else {
                        continue;
                    };
                    let lines: Vec<&str> = text.lines().collect();
                    let Some(n) = lines
                        .iter()
                        .position(|l| l.contains("TenantCreated::class =>"))
                    else {
                        continue;
                    };
                    let jobs: Vec<&str> = lines[n..lines.len().min(n + 12)]
                        .iter()
                        .filter_map(|l| {
                            let t = l.trim();
                            (t.starts_with("Jobs\\") && !t.starts_with("//"))
                                .then(|| t.trim_end_matches(',').trim_end_matches("::class"))
                        })
                        .collect();
                    if !jobs.is_empty() {
                        evidence.push_str(&format!(
                            "; {file}:{} runs `{}` on `TenantCreated`, which only PHP runs",
                            n + 1,
                            jobs.join("`, `")
                        ));
                    }
                }
            }
            return Some(evidence);
        }
        None
    }

    /// The observer methods a write runs before its query and after it, in PHP's order (v0.12),
    /// or `None` with a gap: a package's model events are a (b) gap.
    pub(super) fn write_observers_split(
        &mut self,
        line: u32,
        class: &str,
        kind: WriteKind,
    ) -> Option<super::tx::ObserverCalls> {
        if let Some(why) = self.package_model(class) {
            self.gap(
                line,
                GapClass::ThirdParty,
                "write to a model whose package fires its own model events",
                why,
            );
            return None;
        }
        match self.observer_calls_split(class, kind) {
            Ok(c) => Some(c),
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "write to a model with observers or model events",
                    why,
                );
                None
            }
        }
    }

    /// The observer methods a write runs after its query, in PHP's order, or `None` with a gap:
    /// a package's model events are a (b) gap, an observer method before the query a (not yet).
    pub(super) fn write_observers(
        &mut self,
        line: u32,
        class: &str,
        kind: WriteKind,
    ) -> Option<Vec<(String, String)>> {
        if let Some(why) = self.package_model(class) {
            self.gap(
                line,
                GapClass::ThirdParty,
                "write to a model whose package fires its own model events",
                why,
            );
            return None;
        }
        match self.observer_calls(class, kind) {
            Ok(c) => Some(c),
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "write to a model with observers or model events",
                    why,
                );
                None
            }
        }
    }

    /// The observer calls for `calls` on the model in `var`, split by event: (created, updated,
    /// saved).
    fn split_calls(
        &mut self,
        line: u32,
        var: &str,
        calls: &[(String, String)],
        created_raw: bool,
        changes: bool,
    ) -> Option<(Vec<E>, Vec<E>, Vec<E>)> {
        let (mut created, mut updated, mut saved) = (Vec::new(), Vec::new(), Vec::new());
        for (o, event) in calls {
            let arg = php::Arg {
                name: None,
                value: Expr::Var(var.to_owned()),
                spread: false,
            };
            // A `created` observer that reads `getAttributes()` takes the raw attributes the
            // create left (`cognate_attributes`, bound in the create's branch).
            let raw = created_raw && event == "created";
            if raw {
                self.vars
                    .insert(super::app::RAW_ATTRIBUTES.to_owned(), Ty::Json);
            }
            // An `updated` observer that reads `getChanges()` takes `cognate_changes`, bound in
            // the update's branch (v0.12).
            let outer = self.bind_changes(changes && event == "updated");
            let called = self.call_app(line, o, event, std::slice::from_ref(&arg), None);
            self.restore_changes(outer);
            if raw {
                self.vars.remove(super::app::RAW_ATTRIBUTES);
            }
            let (e, _) = called?;
            match event.as_str() {
                "created" => created.push(e),
                "updated" => updated.push(e),
                _ => saved.push(e),
            }
        }
        Some((created, updated, saved))
    }

    /// `firstOrCreate()` / `updateOrCreate()` at the end of a query chain.
    pub(super) fn upsert(
        &mut self,
        line: u32,
        m: &ir::Model,
        q: &AppQuery,
        update: bool,
        args: &[php::Arg],
    ) -> Option<E> {
        let name = if update {
            "updateOrCreate"
        } else {
            "firstOrCreate"
        };
        if self.write_rules_gap(line, m, Write::Insert) {
            return None;
        }
        for a in args.iter().take(2) {
            if let Expr::Array(items) = &a.value {
                for item in items {
                    if let Some(Expr::Str(k)) = &item.key
                        && let Some((kind, label)) = self.secure_cast_of(m, k)
                        && kind == crate::models::SecureCast::NotModelled
                    {
                        self.secure_gap(line, &format!("{name}()"), m, k, &label);
                        return None;
                    }
                }
            }
        }
        let gap = |t: &mut Self, construct: &str, evidence: String| {
            t.gap(
                line,
                GapClass::NotYet,
                &format!("{name}() {construct}"),
                evidence,
            );
        };
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            gap(self, "with named or spread arguments", String::new());
            return None;
        }
        let Some(Expr::Array(find_items)) = Expr::positional(args, 0) else {
            gap(self, "with a computed array", String::new());
            return None;
        };
        let value_items: &[php::ArrayItem] = &match Expr::positional(args, 1) {
            None => Vec::new(),
            Some(v) if self.mass_known(v) => {
                let (items, sent, _) = self.write_items(line, m, &format!("{name}()"), Some(v))?;
                if let Some((k, _)) = sent.first() {
                    gap(
                        self,
                        "with values the request may leave out",
                        format!("`{k}`"),
                    );
                    return None;
                }
                items
            }
            Some(_) => {
                gap(
                    self,
                    "with computed values",
                    "a closure or a variable as `$values`".to_owned(),
                );
                return None;
            }
        };
        let value_items = &self.fill_items(line, m, &format!("{name}()"), value_items)?;
        let live_only = m.soft
            && q.filters
                .iter()
                .any(|(field, op, _)| field == super::soft::DELETED_AT && *op == "is_null");
        if q.filters.iter().any(|(field, op, _)| {
            *op != "eq_raw" && !(live_only && field == super::soft::DELETED_AT && *op == "is_null")
        }) || !q.groups.is_empty()
            || !q.whens.is_empty()
            || !q.guards.is_empty()
            || !q.order.is_empty()
            || q.limit.is_some()
            || q.lock.is_some()
        {
            gap(
                self,
                "on a filtered query",
                "PHP's find takes the query's clauses and its create doesn't".to_owned(),
            );
            return None;
        }
        let (create_before, create_calls) =
            self.write_observers_split(line, &m.class, WriteKind::Create)?;
        let fill_calls = if update {
            self.write_observers(line, &m.class, WriteKind::Fill)?
        } else {
            Vec::new()
        };
        let fk: Vec<&String> = q
            .filters
            .iter()
            .filter(|(_, op, _)| *op == "eq_raw")
            .map(|(f, _, _)| f)
            .collect();
        let mut find = Vec::new();
        for item in find_items {
            let Some(Expr::Str(k)) = &item.key else {
                gap(self, "with a computed key", String::new());
                return None;
            };
            if !self.fill_key(line, m, &format!("{name}()"), k, None)? {
                gap(
                    self,
                    "whose find has a key that isn't fillable",
                    format!(
                        "`{}::{k}`: PHP looks for it and leaves it out of the new row",
                        m.name
                    ),
                );
                return None;
            }
            let (f, mut v) = self.column_value(line, m, k, &item.value)?;
            if self.app()?.driver == Some(crate::ir::Driver::MySql) {
                crate::mysql_queries::find_as_text(&mut v);
            }
            // PHP's `where($col, null)` is `whereNull`; laravel-rust's `eq` takes the value.
            if matches!(&v, E::App(a) if matches!(&**a, AppE::Column { col: ColTy { from_opt: true, .. }, .. }))
            {
                gap(
                    self,
                    "whose find compares a column with a value that may be null",
                    format!("`{k}`"),
                );
                return None;
            }
            find.push((f, v));
        }
        let mut values = Vec::new();
        for item in value_items {
            let Some(Expr::Str(k)) = &item.key else {
                gap(self, "with a computed key", String::new());
                return None;
            };
            let (f, v) = self.column_value(line, m, k, &item.value)?;
            values.push((f, v));
        }
        let mut seen = std::collections::BTreeSet::new();
        for (f, _) in find.iter().chain(&values) {
            if fk.contains(&f) {
                gap(
                    self,
                    "that sets the relation's foreign key",
                    format!(
                        "PHP overwrites `{f}` with the parent's key. The generator cannot preserve that override."
                    ),
                );
                return None;
            }
        }
        for (f, _) in &find {
            if !seen.insert(f.clone()) {
                gap(self, "with a key given twice", format!("`{f}`"));
                return None;
            }
        }
        seen.clear();
        for (f, _) in &values {
            if !seen.insert(f.clone()) {
                gap(self, "with a key given twice", format!("`{f}`"));
                return None;
            }
        }
        if find.is_empty() {
            gap(self, "with an empty find", String::new());
            return None;
        }
        for (f, _, v) in q.filters.iter().filter(|(_, op, _)| *op == "eq_raw") {
            // PHP's query asks for a foreign key that isn't null too, so it never finds a row by a
            // null key, and creates one.
            if matches!(v, E::App(a) if matches!(&**a, AppE::Column { col, .. } if col.from_opt)) {
                gap(
                    self,
                    "on a relation keyed on a column that may be null",
                    format!("`{f}`"),
                );
                return None;
            }
            find.push((f.clone(), v.clone()));
        }
        let mut stamps = Vec::new();
        for ts in ["created_at", "updated_at"] {
            if m.stamps(ts) && !find.iter().chain(&values).any(|(f, _)| f == ts) {
                stamps.push((ts.to_owned(), self.now_for(m, ts)));
            }
        }
        if values.is_empty() && stamps.is_empty() {
            gap(
                self,
                "that sets nothing beyond its find",
                "The generator requires at least one value for the model's `create()` call."
                    .to_owned(),
            );
            return None;
        }
        let mut compare = Vec::new();
        let mut touch = None;
        if update {
            for (f, v) in &values {
                let field = m.fields.iter().find(|x| x.name == *f)?.clone();
                let cmp = match self.compare_of(m, &field) {
                    Ok(c) => c,
                    Err(why) => {
                        gap(self, "of a value whose change check isn't generated", why);
                        return None;
                    }
                };
                if !Self::compared_write(v, cmp) {
                    gap(
                        self,
                        "of a value PHP keeps in another type than its column's",
                        format!("`{f}`: PHP compares the value as given with the row's"),
                    );
                    return None;
                }
                if let E::App(a) = v
                    && let AppE::Column { col, .. } = &**a
                    && col.encrypted
                {
                    gap(self, "of an `encrypted` column", format!("`{f}`"));
                    return None;
                }
                compare.push(cmp);
            }
            if m.stamps("updated_at") && !values.iter().any(|(f, _)| f == "updated_at") {
                touch = Some(self.now_for(m, "updated_at"));
            }
        }
        // `getChanges()` in an `updated` observer (v0.12): what `fill($values)->save()` changed
        // on the found row, in its column order.
        let changes = if update && !values.is_empty() && self.updated_reads_changes(&fill_calls) {
            let mut sets = Ok(Vec::new());
            for item in value_items {
                let (Ok(list), Some(Expr::Str(k))) = (&mut sets, &item.key) else {
                    break;
                };
                match self.raw_kind(line, m, k, &item.value) {
                    Ok((_, field, kind)) => list.push((field, kind)),
                    Err(why) => sets = Err(why),
                }
            }
            match sets.and_then(|sets| self.changes_map(m, UPSERTED, &sets, touch.is_some())) {
                Ok(changes) => Some(changes),
                Err(why) => {
                    self.changes_why = Some(why);
                    None
                }
            }
        } else {
            None
        };
        // A `created` observer that reads `getAttributes()` (v0.11): the attributes the create
        // leaves, as `create()` gives them.
        let fk_fields: Vec<String> = fk.iter().map(|f| (*f).clone()).collect();
        let created_raw = match self.upsert_raw(line, m, find_items, value_items, &fk_fields) {
            Some(Ok(r)) => Some(r),
            Some(Err(why)) => {
                self.created_raw = Some(Err(why));
                None
            }
            None => None,
        };
        let given: Vec<&php::ArrayItem> = find_items.iter().chain(value_items).collect();
        let held = self.held_after_create(line, m, &given, &fk_fields, true);
        // The observers, on the model the block binds.
        let saved = self
            .vars
            .insert(UPSERTED.to_owned(), Ty::Model(m.name.clone()));
        let calls: Vec<(String, String)> = create_calls
            .iter()
            .chain(fill_calls.iter().filter(|(_, e)| e == "updated"))
            .cloned()
            .collect();
        let split = self.split_calls(
            line,
            UPSERTED,
            &calls,
            created_raw.is_some(),
            changes.is_some(),
        );
        match saved {
            Some(t) => {
                self.vars.insert(UPSERTED.to_owned(), t);
            }
            None => {
                self.vars.remove(UPSERTED);
            }
        }
        let (on_created, on_updated, on_saved) = split?;
        // Observers that run before the insert (v0.12, `body_hooks.rs`): on the new model, built
        // in memory when the find finds nothing.
        let (before, draft_defaults) = if create_before.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let given: Vec<String> = find.iter().chain(&values).map(|(f, _)| f.clone()).collect();
            let mut defaults = Vec::new();
            for f in &m.fields {
                if given.contains(&f.name) {
                    continue;
                }
                let defaultable = f.nullable
                    || matches!(
                        f.ty,
                        FieldType::I16
                            | FieldType::I32
                            | FieldType::I64
                            | FieldType::F32
                            | FieldType::F64
                            | FieldType::Bool
                            | FieldType::Text
                            | FieldType::Json
                    );
                if !defaultable {
                    gap(
                        self,
                        "of a model whose observers run before the insert, with a field a new model can't leave unset",
                        format!("`{}::{}` ({:?})", m.name, f.name, f.ty),
                    );
                    return None;
                }
                defaults.push(f.name.clone());
            }
            for r in &m.relations {
                defaults.push(r.field.clone());
            }
            let columns: Vec<String> = given
                .iter()
                .map(|f| super::app::column_of_name(m, f))
                .collect();
            let calls = self.before_create_calls(line, m, &create_before, &columns)?;
            (calls, defaults)
        };
        let mutable = update
            && (!values.is_empty()
                || on_updated
                    .iter()
                    .chain(&on_saved)
                    .any(|e| writes_var(e, UPSERTED)));
        Some(E::App(Box::new(AppE::Upsert(Box::new(Upsert {
            update,
            live_only,
            model: m.name.clone(),
            connection: q.connection.clone(),
            find,
            values,
            compare,
            stamps,
            touch,
            on_created,
            on_updated,
            on_saved,
            with_created: false,
            held: Some(held),
            mutable,
            created_raw,
            changes,
            before,
            draft_defaults,
        })))))
    }

    /// `$m = <query>->firstOrNew([..], [..])` (and `Model::firstOrNew(..)`): the found row, or a
    /// new model that isn't saved, with `$m->exists` telling them apart. `$m = new Model([..])`
    /// (v0.12) is the new path alone: Eloquent's constructor `fill()`s the attributes as
    /// `firstOrNew()`'s `newModelInstance()` does (Laravel 13.45 `Model::__construct`,
    /// `Builder::newModelInstance`), and nothing is read from the database.
    pub(super) fn draft_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(
            line,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) = s
        else {
            return None;
        };
        let line = *line;
        let Expr::Var(var) = &**target else {
            return None;
        };
        let (prefix, args, fresh) = match &**value {
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "firstOrNew" => ((**object).clone(), args, None),
            Expr::StaticCall {
                class,
                method,
                args,
            } if method == "firstOrNew" && self.ctx.structs.contains_key(class) => (
                Expr::StaticCall {
                    class: class.clone(),
                    method: "query".to_owned(),
                    args: Vec::new(),
                },
                args,
                None,
            ),
            Expr::New { class, args }
                if self.ctx.structs.contains_key(class) && args.len() <= 1 =>
            {
                (Expr::Null, args, self.ctx.structs.get(class).cloned())
            }
            _ => return None,
        };
        self.ctx.app?;
        let gap = |t: &mut Self, construct: &str, evidence: String| {
            t.gap(
                line,
                GapClass::NotYet,
                &format!("firstOrNew() {construct}"),
                evidence,
            );
        };
        if self.vars.contains_key(var) {
            gap(self, "into a variable that exists", format!("`${var}`"));
            return Some(None);
        }
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            gap(self, "with named or spread arguments", String::new());
            return Some(None);
        }
        // `new Model([..])`: its array is the values, there is no find.
        let (find_items, values_at): (&[php::ArrayItem], usize) = if fresh.is_some() {
            (&[], 0)
        } else {
            match Expr::positional(args, 0) {
                Some(Expr::Array(items)) => (items, 1),
                _ => {
                    gap(self, "with a computed array", String::new());
                    return Some(None);
                }
            }
        };
        let value_items: &[php::ArrayItem] = match Expr::positional(args, values_at) {
            None => &[],
            Some(Expr::Array(v)) => v,
            Some(_) => {
                gap(self, "with computed values", String::new());
                return Some(None);
            }
        };
        // PHP evaluates both arrays before the call: each value once, in order.
        let mut out = Vec::new();
        let mut temps: Vec<(String, String, bool)> = Vec::new();
        for (i, item) in find_items.iter().chain(value_items).enumerate() {
            let Some(Expr::Str(k)) = &item.key else {
                gap(self, "with a computed key", String::new());
                return Some(None);
            };
            let Some((v, ty)) = self.expr(line, &item.value) else {
                return Some(None);
            };
            // PHP's `where($col, null)` is `whereNull`: a find value that may be null isn't
            // compared the same way.
            if i < find_items.len() && matches!(ty, Ty::Opt(_) | Ty::OptModel(_) | Ty::Null) {
                gap(
                    self,
                    "whose find compares a column with a value that may be null",
                    format!("`{k}`"),
                );
                return Some(None);
            }
            let temp = format!("cognate_new_{}_{i}", names::ident(var));
            self.vars.insert(temp.clone(), ty);
            out.push(S::Let {
                name: temp.clone(),
                value: v,
                mutable: false,
            });
            temps.push((k.clone(), temp, i < find_items.len()));
        }
        // The find: the query with `where($attributes)`, then `first()`; none for `new`.
        let found = fresh.as_ref().map(|model| {
            (
                E::App(Box::new(AppE::Php {
                    op: "no_row",
                    args: Vec::new(),
                })),
                Ty::OptModel(model.clone()),
            )
        });
        let mut chain = prefix;
        for (k, temp, in_find) in &temps {
            if *in_find {
                chain = Expr::MethodCall {
                    object: Box::new(chain),
                    method: "where".to_owned(),
                    args: vec![
                        php::Arg {
                            name: None,
                            value: Expr::Str(k.clone()),
                            spread: false,
                        },
                        php::Arg {
                            name: None,
                            value: Expr::Var(temp.clone()),
                            spread: false,
                        },
                    ],
                    nullsafe: false,
                };
            }
        }
        let chain = Expr::MethodCall {
            object: Box::new(chain),
            method: "first".to_owned(),
            args: Vec::new(),
            nullsafe: false,
        };
        let Some((query, ty)) = found.or_else(|| self.expr(line, &chain)) else {
            return Some(None);
        };
        let Ty::OptModel(model) = ty else {
            gap(
                self,
                "on something other than a model's query",
                String::new(),
            );
            return Some(None);
        };
        let app = self.ctx.app?;
        let m = app.model(&model)?.clone();
        if let Some(why) = self.package_model(&m.class) {
            self.gap(
                line,
                GapClass::ThirdParty,
                "write to a model whose package fires its own model events",
                why,
            );
            return Some(None);
        }
        let fk: Vec<(String, E)> = match &query {
            _ if fresh.is_some() => Vec::new(),
            E::App(a) => match &**a {
                AppE::Query(q) => {
                    if q.filters
                        .iter()
                        .any(|(_, op, _)| *op != "eq_raw" && *op != "eq")
                    {
                        gap(self, "on a filtered query", String::new());
                        return Some(None);
                    }
                    q.filters
                        .iter()
                        .filter(|(_, op, _)| *op == "eq_raw")
                        .map(|(f, _, v)| (f.clone(), v.clone()))
                        .collect()
                }
                _ => {
                    gap(self, "of another shape", String::new());
                    return Some(None);
                }
            },
            _ => {
                gap(self, "of another shape", String::new());
                return Some(None);
            }
        };
        // The new model is filled: the keys mass assignment drops stay in the find alone, and a
        // value of theirs isn't computed.
        let call = if fresh.is_some() {
            "new model's fill()"
        } else {
            "firstOrNew()"
        };
        let items: Vec<&php::ArrayItem> = find_items.iter().chain(value_items).collect();
        let mut filled = Vec::new();
        for ((k, temp, in_find), item) in temps.into_iter().zip(items) {
            let value = (!in_find).then_some(&item.value);
            match self.fill_key(line, &m, call, &k, value) {
                Some(true) => filled.push((k, temp, in_find)),
                Some(false) if in_find => {}
                Some(false) => {
                    out.retain(|s| !matches!(s, S::Let { name, .. } if *name == temp));
                }
                None => return Some(None),
            }
        }
        let temps = filled;
        // `getAttributes()` of the new model (v0.11), when a `created` observer reads it.
        let mut raw: Result<Vec<(String, String, &'static str)>, String> = Ok(Vec::new());
        if self.observers_read_attributes(&m.class) {
            if self.model_has_default_attributes(&m.class) {
                raw =
                    Err("the model's `$attributes` defaults come before the given ones".to_owned());
            }
            for (k, temp, _) in &temps {
                let Ok(r) = &mut raw else { break };
                if r.iter().any(|(c, _, _)| c == k) {
                    continue;
                }
                // A value only known as PHP's value (a key of an array, say) into a column
                // whose cast, if it has one, doesn't change a value it is set to (`field_cast`,
                // `sets_through_cast`): `fill()` keeps it as given, so `getAttributes()` gives
                // that value, whatever its type (the temporary that holds it). Into a column
                // whose cast does (`encrypted`, `hashed`, a JSON cast, a date), PHP keeps what
                // the cast makes of it: `raw_kind` decides.
                if self.vars.get(temp) == Some(&Ty::Json)
                    && self.field_cast(&m, k).is_ok_and(|c| {
                        c.as_deref()
                            .is_none_or(|c| !super::app::sets_through_cast(c))
                    })
                {
                    r.push((k.clone(), temp.clone(), "given_json"));
                    continue;
                }
                match self.raw_kind(line, &m, k, &Expr::Var(temp.clone())) {
                    Ok(e) => r.push(e),
                    Err(why) => raw = Err(why),
                }
            }
        } else {
            raw = Err("no `created` observer reads it".to_owned());
        }
        // The new model: `array_merge($attributes, $values)`, then the relation's key.
        let mut given: Vec<(String, E)> = Vec::new();
        for (k, temp, _) in &temps {
            let Some((f, v)) = self.column_value(line, &m, k, &Expr::Var(temp.clone())) else {
                return Some(None);
            };
            given.retain(|(x, _)| *x != f);
            given.push((f, v));
        }
        for (f, v) in fk {
            if given.iter().any(|(x, _)| *x == f) {
                gap(
                    self,
                    "that sets the relation's foreign key",
                    format!("`{f}`"),
                );
                return Some(None);
            }
            if let Ok(r) = &mut raw {
                let kind = match m.fields.iter().find(|x| x.name == f).map(|x| &x.ty) {
                    Some(FieldType::I64 | FieldType::I32 | FieldType::I16) => Some("int"),
                    Some(FieldType::Text | FieldType::Uuid) => Some("text"),
                    _ => None,
                };
                match kind {
                    Some(k) => r.push((super::app::column_of_name(&m, &f), f.clone(), k)),
                    None => raw = Err(format!("the foreign key `{f}`'s type")),
                }
            }
            given.push((f, v));
        }
        let mut defaults = Vec::new();
        for f in &m.fields {
            if given.iter().any(|(x, _)| *x == f.name) {
                continue;
            }
            let defaultable = f.nullable
                || matches!(
                    f.ty,
                    FieldType::I16
                        | FieldType::I32
                        | FieldType::I64
                        | FieldType::F32
                        | FieldType::F64
                        | FieldType::Bool
                        | FieldType::Text
                        | FieldType::Json
                );
            if !defaultable {
                gap(
                    self,
                    "of a model with a field a new model can't leave unset",
                    format!("`{}::{}` ({:?})", m.name, f.name, f.ty),
                );
                return Some(None);
            }
            defaults.push(f.name.clone());
        }
        for r in &m.relations {
            defaults.push(r.field.clone());
        }
        let connection = match &query {
            E::App(a) => match &**a {
                AppE::Query(q) => q.connection.clone(),
                _ => None,
            },
            _ => None,
        };
        let snapshots: Vec<String> = m
            .fields
            .iter()
            .filter(|f| self.compare_of(&m, f).is_ok())
            .map(|f| f.name.clone())
            .collect();
        self.vars.insert(var.clone(), Ty::Model(model.clone()));
        self.vars.insert(exists_flag(var), Ty::Bool);
        self.hold_draft(var, &model);
        let scope = self.scopes.last().copied().unwrap_or(0);
        self.drafts.insert(
            var.clone(),
            DraftVar {
                model: model.clone(),
                given: given.iter().map(|(f, _)| f.clone()).collect(),
                snapshots: snapshots.clone(),
                assigned: Vec::new(),
                connection,
                raw,
                kinds: Ok(Vec::new()),
                scope,
            },
        );
        out.push(S::App(Box::new(AppS::DraftNew(Box::new(DraftNew {
            var: var.clone(),
            model,
            query,
            given,
            defaults,
            snapshots,
        })))));
        Some(Some(out))
    }

    /// `$m->x = $value` on a model `firstOrNew()` gave: the attribute changes, and the insert
    /// writes it.
    pub(super) fn draft_set(
        &mut self,
        line: u32,
        var: &str,
        column: &str,
        op: php::AssignOp,
        value: &Expr,
    ) -> Option<Vec<S>> {
        let d = self.drafts.get(var)?.clone();
        let m = self.ctx.app?.models.get(&d.model)?.clone();
        if op != php::AssignOp::Assign {
            self.gap(
                line,
                GapClass::NotYet,
                "compound assignment to an attribute of a model firstOrNew() gave",
                format!("`${var}->{column}`"),
            );
            return None;
        }
        let Some(field) = m.fields.iter().find(|f| column_of(f) == column).cloned() else {
            self.gap(
                line,
                GapClass::NotYet,
                "write of a column the model doesn't map",
                super::app::unmapped_column(&m, column),
            );
            return None;
        };
        if let Some((kind, label)) = self.secure_cast_of(&m, column)
            && kind == crate::models::SecureCast::NotModelled
        {
            self.secure_gap(line, "attribute set", &m, column, &label);
            return None;
        }
        let cmp = match self.compare_of(&m, &field) {
            Ok(c) => c,
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "attribute of a type `save()`'s change check doesn't compare yet",
                    why,
                );
                return None;
            }
        };
        let (f, v) = self.column_value(line, &m, column, value)?;
        if !Self::compared_write(&v, cmp) {
            self.gap(
                line,
                GapClass::NotYet,
                "attribute set to a value PHP keeps in another type than its column's",
                format!("`{}::{column}`", m.name),
            );
            return None;
        }
        if let E::App(a) = &v
            && let AppE::Column { col, .. } = &**a
            && col.encrypted
        {
            self.gap(
                line,
                GapClass::NotYet,
                "attribute set on an `encrypted` column",
                format!("`{}::{column}`", m.name),
            );
            return None;
        }
        // `getAttributes()` (v0.11): a new attribute takes the next place, one set again keeps
        // its place.
        let raw_entry = match self.drafts.get(var).map(|d| &d.raw) {
            Some(Ok(r)) if !r.iter().any(|(c, _, _)| c == column) => {
                Some(self.raw_kind(line, &m, column, value))
            }
            _ => None,
        };
        if let Some(d) = self.drafts.get_mut(var) {
            match raw_entry {
                Some(Ok(e)) => {
                    if let Ok(r) = &mut d.raw {
                        r.push(e);
                    }
                }
                Some(Err(why)) => d.raw = Err(why),
                None => {}
            }
        }
        // `getChanges()` after the found row's update (v0.12): how PHP holds the value set.
        let kind = self
            .model_updated_reads_changes(&m.class)
            .then(|| self.raw_kind(line, &m, column, value).map(|(_, _, k)| k));
        if let Some(d) = self.drafts.get_mut(var) {
            match kind {
                Some(Ok(kind)) => {
                    if let Ok(list) = &mut d.kinds {
                        list.retain(|(x, _)| *x != f);
                        list.push((f.clone(), kind));
                    }
                }
                Some(Err(why)) => d.kinds = Err(why),
                None => {}
            }
        }
        if let Some(d) = self.drafts.get_mut(var)
            && !d.assigned.contains(&f)
        {
            d.assigned.push(f.clone());
        }
        Some(vec![
            S::App(Box::new(AppS::SetField {
                var: var.to_owned(),
                field: f.clone(),
                op: "=",
                value: v,
            })),
            S::Assign {
                name: set_flag(var, &f),
                value: E::Bool(true),
            },
        ])
    }

    /// `$m->save()` of a model `firstOrNew()` gave: an insert when it is new, Eloquent's update of
    /// the changed attributes when it was found, and the observers of each path.
    pub(super) fn draft_save(&mut self, line: u32, var: &str) -> Option<Vec<S>> {
        let d = self.drafts.get(var)?.clone();
        let m = self.ctx.app?.models.get(&d.model)?.clone();
        self.connection_is_known(line, &m.class)?;
        if self.write_rules_gap(line, &m, Write::Insert) {
            return None;
        }
        if self.scopes.last().copied().unwrap_or(0) != d.scope {
            self.gap(
                line,
                GapClass::NotYet,
                "save() of a model firstOrNew() gave, in another block than the firstOrNew()",
                format!("`${var}`"),
            );
            return None;
        }
        let create_calls = self.write_observers(line, &m.class, WriteKind::Create)?;
        let fill_calls = self.write_observers(line, &m.class, WriteKind::Fill)?;
        let calls: Vec<(String, String)> = create_calls
            .iter()
            .chain(fill_calls.iter().filter(|(_, e)| e == "updated"))
            .cloned()
            .collect();
        // A `created` observer that reads `getAttributes()` (v0.11): the attributes the insert
        // leaves, the ones the code set only when it did, then `updated_at`, `created_at` and
        // the new key, as `performInsert` adds them. PHP holds a stamp without a date cast as the
        // text it wrote.
        let uncast_stamp = ["updated_at", "created_at"].into_iter().find(|ts| {
            m.stamps(ts)
                && m.fields
                    .iter()
                    .any(|f| f.name == *ts && f.uncast_time.is_some())
        });
        let created_raw = match &d.raw {
            Ok(_) if self.observers_read_attributes(&m.class) && uncast_stamp.is_some() => {
                self.created_raw = Some(Err(format!(
                    "`{}`, a time column without a date cast",
                    uncast_stamp.unwrap_or_default()
                )));
                None
            }
            Ok(r) if self.observers_read_attributes(&m.class) => {
                let mut attrs = r.clone();
                let mut when = Vec::new();
                for (key, field, _) in &attrs {
                    if d.assigned.contains(field) && !d.given.contains(field) {
                        when.push((key.clone(), set_flag(var, field)));
                    }
                }
                for ts in ["updated_at", "created_at"] {
                    if m.stamps(ts) && !attrs.iter().any(|(_, x, _)| x == ts) {
                        attrs.push((ts.to_owned(), ts.to_owned(), "opt_time"));
                    }
                }
                if let Some(key) = m.fields.iter().find(|f| f.name == "id")
                    && matches!(key.ty, FieldType::I64 | FieldType::I32)
                    && !attrs.iter().any(|(_, x, _)| x == "id")
                {
                    attrs.push(("id".to_owned(), "id".to_owned(), "int"));
                }
                Some(E::App(Box::new(AppE::RawAttributes {
                    var: var.to_owned(),
                    attrs,
                    when,
                })))
            }
            Err(why) => {
                self.created_raw = Some(Err(why.clone()));
                None
            }
            _ => None,
        };
        let mut compare = Vec::new();
        for f in &d.assigned {
            let field = m.fields.iter().find(|x| x.name == *f)?.clone();
            let cmp = self.compare_of(&m, &field).ok()?;
            compare.push((f.clone(), cmp));
        }
        let touch = (m.stamps("updated_at") && !d.assigned.iter().any(|f| f == "updated_at"))
            .then(|| self.now_for(&m, "updated_at"));
        // `getChanges()` in an `updated` observer (v0.12): what the found row's update changed,
        // in its column order.
        let changes = if !compare.is_empty() && self.updated_reads_changes(&fill_calls) {
            let sets = d.kinds.clone().and_then(|list| {
                compare
                    .iter()
                    .map(|(f, _)| {
                        list.iter()
                            .find(|(x, _)| x == f)
                            .map(|(x, k)| (x.clone(), *k))
                            .ok_or_else(|| format!("how PHP holds `{f}` isn't known"))
                    })
                    .collect::<Result<Vec<_>, String>>()
            });
            match sets.and_then(|sets| self.changes_map(&m, var, &sets, touch.is_some())) {
                Ok(changes) => Some(changes),
                Err(why) => {
                    self.changes_why = Some(why);
                    None
                }
            }
        } else {
            None
        };
        let (on_created, on_updated, on_saved) =
            self.split_calls(line, var, &calls, created_raw.is_some(), changes.is_some())?;
        let mut stamps = Vec::new();
        for ts in ["created_at", "updated_at"] {
            if m.stamps(ts) && !d.given.iter().chain(&d.assigned).any(|f| f == ts) {
                stamps.push((ts.to_owned(), self.now_for(&m, ts)));
            }
        }
        let flagged = d
            .assigned
            .iter()
            .filter(|f| !d.given.contains(f))
            .cloned()
            .collect();
        let json = m
            .fields
            .iter()
            .filter(|x| x.ty == FieldType::Json)
            .filter(|x| d.given.contains(&x.name) || d.assigned.contains(&x.name))
            .map(|x| x.name.clone())
            .collect();
        let connection = d.connection.clone();
        self.drafts.remove(var);
        Some(vec![S::App(Box::new(AppS::DraftSave(Box::new(
            DraftSave {
                var: var.to_owned(),
                model: m.name.clone(),
                connection,
                given: d.given.clone(),
                flagged,
                json,
                compare,
                stamps,
                touch,
                on_created,
                on_updated,
                on_saved,
                created_raw,
                changes,
            },
        ))))])
    }

    /// `$m->exists` and the other attributes of a model `firstOrNew()` gave, before its `save()`:
    /// the flag, or a gap for an attribute PHP's new model may not have.
    pub(super) fn draft_prop(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let Expr::Var(var) = &**object else {
            return None;
        };
        let d = self.drafts.get(var)?.clone();
        if name == "exists" {
            return Some(Some((E::Var(exists_flag(var), Ty::Bool), Ty::Bool)));
        }
        let m = self.ctx.app?.models.get(&d.model)?;
        let field = m.fields.iter().find(|f| column_of(f) == name.as_str())?;
        if d.given.contains(&field.name) || d.assigned.contains(&field.name) {
            return None;
        }
        self.gap(
            line,
            GapClass::NotYet,
            "attribute of a model firstOrNew() gave, read before its save()",
            format!("`${var}->{name}`: a new model doesn't have it (PHP reads null)"),
        );
        Some(None)
    }
}
