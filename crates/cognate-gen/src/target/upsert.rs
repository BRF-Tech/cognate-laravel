//! Eloquent's find-or-create family (`body_upsert.rs`) as laravel-rust 0.1.5 code:
//! `M::first_or_create(cond, create!(M { .. })).found_or_created()` (src/model/write.rs:557-571:
//! the find, then `insert_or_first`, which takes a savepoint inside a transaction and reads the row
//! on a unique violation), a new model built in memory for `firstOrNew()` (its struct with the
//! `#[model]` macro's `__connection` field, src/model-macros model.rs:190-194, inserted with
//! `M::create()`'s setters, model.rs:331-336), and Eloquent's change check before an update.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::top;
use crate::body::E;
use crate::body::app::AppE;
use crate::body::upsert::{Cmp, DraftNew, DraftSave, UPSERTED, Upsert, exists_flag, set_flag, was};
use crate::ir::{FieldType, Model};
use crate::names;

thread_local! {
    /// The models of the app being written whose `id` isn't `Copy` (text): a query takes a copy of
    /// it, for the handler goes on using the model.
    static CLONED_KEYS: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// The writes PHP may make again (`crate::untraced`).
    static UNTRACED: RefCell<BTreeSet<crate::untraced::Write>> = const { RefCell::new(BTreeSet::new()) };
}

pub fn set_cloned_keys(models: &[Model]) {
    let cloned = models
        .iter()
        .filter(|m| {
            m.fields.iter().any(|f| {
                f.name == "id"
                    && !matches!(
                        f.ty,
                        FieldType::I16 | FieldType::I32 | FieldType::I64 | FieldType::Uuid
                    )
            })
        })
        .map(|m| m.name.clone())
        .collect();
    CLONED_KEYS.with(|keys| *keys.borrow_mut() = cloned);
}

pub fn set_untraced(writes: &BTreeSet<crate::untraced::Write>) {
    UNTRACED.with(|known| known.borrow_mut().clone_from(writes));
}

/// A statement's code, where its one write is of the clock's time and leaves nothing PHP would see:
/// it doesn't keep the request from PHP (`php_touched.rs`).
pub fn unmarked(st: &crate::body::S, code: &str) -> String {
    let known = crate::untraced::clock_write(st)
        .filter(|write| UNTRACED.with(|known| known.borrow().contains(write)));
    let Some(name) = known.map(|write| names::string_literal(&crate::untraced::named(&write)))
    else {
        return code.to_owned();
    };
    let mut out = String::new();
    for line in code.lines() {
        let text = line.trim_start();
        match text.strip_suffix(".await?;") {
            Some(write)
                if write == "cognate_update" || write.starts_with("laravel::model::update!(") =>
            {
                let ind = &line[..line.len() - text.len()];
                let _ = writeln!(out, "{ind}crate::php::unmarked({name}, {write}).await?;");
            }
            _ => {
                let _ = writeln!(out, "{line}");
            }
        }
    }
    out
}

/// The query of the row the model `v` was read from.
pub fn row_of(model: &str, v: &str) -> String {
    let cloned = CLONED_KEYS.with(|keys| keys.borrow().contains(model));
    let clone = if cloned { ".clone()" } else { "" };
    format!("{model}::query().filter({model}::id.eq({v}.id{clone}))")
}

/// `value != original` as Eloquent's `originalIsEquivalent` decides it.
pub fn differs(value: &str, original: &str, cmp: Cmp) -> String {
    match cmp {
        Cmp::Eq | Cmp::Bool => format!("{value} != {original}"),
        Cmp::Json => format!("!crate::php::json_same(&{value}, &{original})"),
        Cmp::JsonOpt => {
            format!("!crate::php::json_same_opt({value}.as_ref(), {original}.as_ref())")
        }
        Cmp::Time => format!("crate::php::time_changed({value}, {original})"),
        Cmp::TimeOpt => format!("crate::php::time_changed_opt({value}, {original})"),
        Cmp::Float => format!("crate::php::float_changed({value}, {original})"),
        Cmp::FloatText => format!("crate::php::float_text_changed({value}, {original})"),
        Cmp::Sent => unreachable!("only a filled value is compared as it was sent"),
    }
}

/// [`differs`] of a value a fill gives a column, held in `value`.
fn fill_differs(e: &E, value: &str, original: &str, cmp: Cmp) -> String {
    if cmp != Cmp::Sent {
        return differs(value, original, cmp);
    }
    let Some((sent, day)) = crate::body::number::sent_value(e) else {
        unreachable!("a value the request sent");
    };
    if day {
        format!("crate::php::day_changed({}, {original})", top(sent))
    } else {
        format!(
            "crate::php::sent_changed(&{}, &serde_json::json!({original}))",
            super::expr(sent)
        )
    }
}

/// The update of the row with the model `v`'s id: `sets` are the columns with their values, each
/// with its check when there are others: Eloquent writes the columns that changed
/// (`getDirty()`), and another request may have written the rest since the model was read.
pub fn write_row(model: &str, v: &str, sets: &[(String, String, Option<String>)]) -> Vec<String> {
    let rows = row_of(model, v);
    if sets.iter().all(|(_, _, check)| check.is_none()) {
        let sets: Vec<String> = sets.iter().map(|(f, e, _)| format!("{f}: {e}")).collect();
        return vec![format!(
            "laravel::model::update!({rows} {{ {} }}).await?;",
            sets.join(", ")
        )];
    }
    let mut lines = vec![format!("let mut cognate_update = {rows}.update();")];
    for (f, e, check) in sets {
        let set = format!("cognate_update = cognate_update.{f}({e});");
        lines.push(match check {
            Some(check) => format!("if {check} {{ {set} }}"),
            None => set,
        });
    }
    lines.push("cognate_update.await?;".to_owned());
    lines
}

/// `let cognate_d<i> = <differs>;` for each compared value (v0.12, `body_changes.rs`), written on
/// their own lines at `ind`; the flags, for the change check's condition.
pub fn dirty_flags(s: &mut String, dirty: &[String], ind: &str) -> Vec<String> {
    dirty
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let flag = crate::body::changes::dirty_flag(i);
            let _ = writeln!(s, "{ind}let {flag} = {d};");
            flag
        })
        .collect()
}

/// The same, inline (`let cognate_d0 = ..; let cognate_d1 = ..; `), for a block on one line.
fn dirty_flags_inline(b: &mut String, dirty: &[String]) -> Vec<String> {
    dirty
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let flag = crate::body::changes::dirty_flag(i);
            let _ = write!(b, "let {flag} = {d}; ");
            flag
        })
        .collect()
}

/// `updated_at`'s flag: the fresh timestamp (`cognate_now`) differs from the model's, as
/// `originalIsEquivalent` compares `fromDateTime()` of both (whole seconds).
pub fn touched(v: &str, now: &E) -> String {
    format!(
        "let {} = {};",
        crate::body::changes::TOUCHED,
        stamp_differs(v, now)
    )
}

fn stamp_differs(v: &str, now: &E) -> String {
    let nullable =
        matches!(now, E::App(e) if matches!(&**e, AppE::Column { col, .. } if col.nullable));
    let cmp = if nullable { Cmp::TimeOpt } else { Cmp::Time };
    differs("cognate_now", &format!("{v}.updated_at"), cmp)
}

/// `let cognate_changes = {..};`: `getChanges()` for the `updated` observers.
pub fn bind_changes(changes: &E) -> String {
    format!(
        "let {} = {};",
        crate::body::app::RAW_CHANGES,
        super::expr(changes)
    )
}

/// `updated_at` in [`write_row`]. In the second the row was written in it hasn't changed and the
/// row keeps its own, which may have a fraction. The column is named all the same:
/// laravel-rust's query sets it otherwise.
pub fn stamp(v: &str, now: &E) -> (String, String, Option<String>) {
    let value = format!(
        "if {} {{ cognate_now.clone() }} else {{ {v}.updated_at.clone() }}",
        stamp_differs(v, now)
    );
    ("updated_at".to_owned(), value, None)
}

/// An observer call whose value is dropped.
fn calls(list: &[E]) -> String {
    list.iter()
        .map(|e| format!("let _ = {}; ", top(e)))
        .collect()
}

/// The variable of the connection that was current before [`on_connection`].
const CURRENT: &str = "cognate_current";

/// Observer calls of a write, on the connection that was current when the write names its own: PHP
/// runs them with that one, inside the write's savepoint and `catch` all the same.
fn hooks(connection: &Option<String>, list: &[E]) -> String {
    let calls = calls(list);
    if connection.is_none() || list.is_empty() {
        return calls;
    }
    format!(
        "laravel::db::using_connection({CURRENT}.clone(), async {{ {calls}Ok::<_, laravel::Error>(()) }}).await?; "
    )
}

/// The code with a model pinned to a connection run on it, but for its [`hooks`].
fn on_connection(connection: &Option<String>, code: String, value: bool) -> String {
    let Some(c) = connection else {
        return code;
    };
    let conn = super::connection(c);
    let observed = code.contains(CURRENT);
    let run = if value {
        format!(
            "laravel::db::using_connection({conn}, async {{ Ok::<_, laravel::Error>({code}) }}).await?"
        )
    } else {
        format!(
            "laravel::db::using_connection({conn}, async {{ {code} Ok::<_, laravel::Error>(()) }}).await?;"
        )
    };
    if !observed {
        return run;
    }
    format!("{{ let {CURRENT} = laravel::db::manager().default_connection_name(); {run} }}")
}

/// `firstOrCreate()` / `updateOrCreate()`: a block whose value is the model (or the model and
/// whether the call created it).
pub fn upsert(u: &Upsert) -> String {
    let m = &u.model;
    let mut b = String::from("{ ");
    for (i, (_, v)) in u.find.iter().enumerate() {
        let _ = write!(b, "let cognate_f{i} = {}; ", top(v));
    }
    for (i, (_, v)) in u.values.iter().enumerate() {
        let _ = write!(b, "let cognate_v{i} = {}; ", top(v));
    }
    let mut cond: Vec<String> = u
        .find
        .iter()
        .enumerate()
        .map(|(i, (f, _))| format!("{m}::{f}.eq(cognate_f{i}.clone())"))
        .collect();
    if u.live_only {
        cond.push(format!("{m}::deleted_at.is_null()"));
    }
    let hooked = !u.before.is_empty() || !u.on_created.is_empty() || !u.on_saved.is_empty();
    // `updateOrCreate()` saves the row it found.
    let found_saves = u.update && !(u.values.is_empty() && u.on_saved.is_empty());
    let created = if found_saves || u.with_created {
        "cognate_created"
    } else {
        "_"
    };
    let mutable = if u.mutable { "mut " } else { "" };
    // A JSON column's value stays as given; the database may have reordered its keys.
    let kept = |row: &str| -> String {
        u.values
            .iter()
            .enumerate()
            .filter(|(_, (_, v))| super::app_code::keeps_order(v))
            .map(|(i, (f, _))| format!("{row}.{f} = cognate_v{i}.clone(); "))
            .collect()
    };
    if !hooked {
        let mut parts: Vec<String> = u
            .values
            .iter()
            .enumerate()
            .map(|(i, (f, _))| format!("{f}: cognate_v{i}.clone()"))
            .collect();
        parts.extend(u.stamps.iter().map(|(f, e)| format!("{f}: {}", top(e))));
        let kept = kept("cognate_row");
        let made = if kept.is_empty() {
            "Created(cognate_row) => (cognate_row, true)".to_owned()
        } else {
            format!("Created(mut cognate_row) => {{ {kept}(cognate_row, true) }}")
        };
        let found_or_created = format!(
            "match {m}::first_or_create({}, laravel::model::create!({m} {{ {}, .. }})).found_or_created().await? {{ laravel::model::FoundOrCreated::Found(cognate_row) => (cognate_row, false), laravel::model::FoundOrCreated::{made} }}",
            cond.join(" & "),
            parts.join(", ")
        );
        let _ = write!(
            b,
            "let ({mutable}{UPSERTED}, {created}) = {found_or_created}; "
        );
    } else {
        // The find; when it finds nothing, PHP's `create()` with every event it fires, inside the
        // savepoint and the `catch` of `createOrFirst()` (`crate::php::create_or_first`): what an
        // observer throws takes the insert back in a transaction, and a unique violation, the
        // insert's or an observer's, reads the row.
        let mut given: Vec<String> = Vec::new();
        for (i, (f, _)) in u.find.iter().enumerate() {
            if !u.values.iter().any(|(x, _)| x == f) {
                given.push(format!("{f}: cognate_f{i}.clone()"));
            }
        }
        for (i, (f, _)) in u.values.iter().enumerate() {
            given.push(format!("{f}: cognate_v{i}.clone()"));
        }
        let filter = cond.join(" & ");
        let _ = write!(
            b,
            "let ({mutable}{UPSERTED}, {created}) = match {m}::query().filter({filter}).first().await? {{ Some(cognate_row) => (cognate_row, false), None => crate::php::create_or_first(async || -> laravel::Result<{m}> {{ "
        );
        // Observers before the insert (v0.12, `body_hooks.rs`) read the new model in memory.
        if !u.before.is_empty() {
            let mut draft = given.clone();
            draft.extend(
                u.draft_defaults
                    .iter()
                    .map(|f| format!("{f}: Default::default()")),
            );
            draft.push("__connection: Default::default()".to_owned());
            let _ = write!(
                b,
                "let {} = {m} {{ {} }}; {}",
                crate::body::hooks::DRAFT,
                draft.join(", "),
                hooks(&u.connection, &u.before)
            );
        }
        // A `created` observer that reads `getAttributes()`: the raw attributes the create left.
        let raw = match &u.created_raw {
            Some(attrs) => format!(
                "let {} = {}; ",
                crate::body::app::RAW_ATTRIBUTES,
                super::expr(&E::App(Box::new(crate::body::AppE::RawAttributes {
                    var: UPSERTED.to_owned(),
                    attrs: attrs.clone(),
                    when: Vec::new(),
                })))
            ),
            None => String::new(),
        };
        given.extend(u.stamps.iter().map(|(f, e)| format!("{f}: {}", top(e))));
        let writes = u
            .on_created
            .iter()
            .chain(&u.on_saved)
            .any(|e| crate::body::upsert::writes_var(e, UPSERTED));
        let kept = kept(UPSERTED);
        let _ = write!(
            b,
            "let {}{UPSERTED} = laravel::model::create!({m} {{ {}, .. }}).await?; {kept}{raw}{}{}Ok({UPSERTED}) }}, async {{ {m}::query().filter({filter}).shared_lock().first().await }}).await? }}; ",
            if writes || !kept.is_empty() {
                "mut "
            } else {
                ""
            },
            given.join(", "),
            hooks(&u.connection, &u.on_created),
            hooks(&u.connection, &u.on_saved)
        );
    }
    if found_saves {
        b.push_str("if !cognate_created { ");
        if !u.values.is_empty() {
            let dirty: Vec<String> = u
                .values
                .iter()
                .zip(&u.compare)
                .enumerate()
                .map(|(i, ((f, _), c))| {
                    differs(&format!("cognate_v{i}"), &format!("{UPSERTED}.{f}"), *c)
                })
                .collect();
            let dirty = match &u.changes {
                Some(_) => dirty_flags_inline(&mut b, &dirty),
                None => dirty,
            };
            let _ = write!(b, "if {} {{ ", dirty.join(" || "));
            let mut sets: Vec<_> = u
                .values
                .iter()
                .enumerate()
                .map(|(i, (f, _))| {
                    let check = (u.values.len() > 1).then(|| dirty[i].clone());
                    (f.clone(), format!("cognate_v{i}.clone()"), check)
                })
                .collect();
            if let Some(t) = &u.touch {
                let _ = write!(b, "let cognate_now = {}; ", top(t));
                if u.changes.is_some() {
                    let _ = write!(b, "{} ", touched(UPSERTED, t));
                }
                sets.push(stamp(UPSERTED, t));
            }
            let _ = write!(b, "{} ", write_row(m, UPSERTED, &sets).join(" "));
            for (i, (f, _)) in u.values.iter().enumerate() {
                let _ = write!(b, "{UPSERTED}.{f} = cognate_v{i}; ");
            }
            if u.touch.is_some() {
                let _ = write!(b, "{UPSERTED}.updated_at = cognate_now; ");
            }
            if let Some(c) = &u.changes {
                let _ = write!(b, "{} ", bind_changes(c));
            }
            b.push_str(&hooks(&u.connection, &u.on_updated));
            b.push_str("} ");
            if u.compare.iter().any(|c| c.shown()) {
                b.push_str("else { ");
                for (i, ((f, _), c)) in u.values.iter().zip(&u.compare).enumerate() {
                    if c.shown() {
                        let _ = write!(b, "{UPSERTED}.{f} = cognate_v{i}; ");
                    }
                }
                b.push_str("} ");
            }
        }
        b.push_str(&hooks(&u.connection, &u.on_saved));
        b.push_str("} ");
    }
    if u.with_created {
        let _ = write!(b, "({UPSERTED}, cognate_created)");
    } else {
        b.push_str(UPSERTED);
    }
    b.push_str(" }");
    on_connection(&u.connection, b, true)
}

/// `$m = ..->firstOrNew(..)`: the found row, or the new model with its given attributes and the
/// others at their defaults; then each field's value before the code's changes, and whether the
/// code set it.
pub fn draft_new(s: &mut String, d: &DraftNew, ind: &str) {
    let v = names::ident(&d.var);
    let mut fields: Vec<String> = d
        .given
        .iter()
        .map(|(f, e)| format!("{f}: {}", top(e)))
        .collect();
    fields.extend(
        d.defaults
            .iter()
            .map(|f| format!("{f}: Default::default()")),
    );
    fields.push("__connection: Default::default()".to_owned());
    let _ = writeln!(s, "{ind}#[allow(unused_mut)]");
    let _ = writeln!(
        s,
        "{ind}let (mut {v}, mut {}) = match {} {{ Some(cognate_row) => (cognate_row, true), None => ({} {{ {} }}, false) }};",
        exists_flag(&d.var),
        top(&d.query),
        d.model,
        fields.join(", ")
    );
    for f in &d.snapshots {
        let _ = writeln!(s, "{ind}#[allow(unused_variables)]");
        let _ = writeln!(s, "{ind}let {} = {v}.{f}.clone();", was(&d.var, f));
        let _ = writeln!(
            s,
            "{ind}#[allow(unused_mut, unused_variables, unused_assignments)]"
        );
        let _ = writeln!(s, "{ind}let mut {} = false;", set_flag(&d.var, f));
    }
}

/// `$m->save()` of a model `firstOrNew()` gave.
pub fn draft_save(s: &mut String, d: &DraftSave, ind: &str) {
    let v = names::ident(&d.var);
    let m = &d.model;
    let mut b = String::new();
    let _ = write!(b, "if {} {{ ", exists_flag(&d.var));
    if !d.compare.is_empty() {
        let dirty: Vec<String> = d
            .compare
            .iter()
            .map(|(f, c)| differs(&format!("{v}.{f}"), &was(&d.var, f), *c))
            .collect();
        let dirty = match &d.changes {
            Some(_) => dirty_flags_inline(&mut b, &dirty),
            None => dirty,
        };
        let _ = write!(b, "if {} {{ ", dirty.join(" || "));
        let mut sets: Vec<_> = d
            .compare
            .iter()
            .zip(&dirty)
            .map(|((f, _), flag)| {
                let check = (d.compare.len() > 1).then(|| flag.clone());
                (f.clone(), format!("{v}.{f}.clone()"), check)
            })
            .collect();
        if let Some(t) = &d.touch {
            let _ = write!(b, "let cognate_now = {}; ", top(t));
            if d.changes.is_some() {
                let _ = write!(b, "{} ", touched(&v, t));
            }
            sets.push(stamp(&v, t));
        }
        let _ = write!(b, "{} ", write_row(m, &v, &sets).join(" "));
        if d.touch.is_some() {
            let _ = write!(b, "{v}.updated_at = cognate_now; ");
        }
        if let Some(c) = &d.changes {
            let _ = write!(b, "{} ", bind_changes(c));
        }
        b.push_str(&hooks(&d.connection, &d.on_updated));
        b.push_str("} ");
    }
    b.push_str("} else { let mut cognate_create = ");
    let _ = write!(b, "{m}::create(); ");
    for f in &d.given {
        let _ = write!(b, "cognate_create = cognate_create.{f}({v}.{f}.clone()); ");
    }
    for f in &d.flagged {
        let _ = write!(
            b,
            "if {} {{ cognate_create = cognate_create.{f}({v}.{f}.clone()); }} ",
            set_flag(&d.var, f)
        );
    }
    for (f, e) in &d.stamps {
        let _ = write!(b, "cognate_create = cognate_create.{f}({}); ", top(e));
    }
    // From here the model is in the database; nothing reads the flag after `save()`.
    if d.json.is_empty() {
        let _ = write!(b, "{v} = cognate_create.await?; ");
    } else {
        b.push_str("let mut cognate_row = cognate_create.await?; ");
        for f in &d.json {
            let keep = format!("cognate_row.{f} = {v}.{f}.clone();");
            let _ = if d.given.contains(f) {
                write!(b, "{keep} ")
            } else {
                write!(b, "if {} {{ {keep} }} ", set_flag(&d.var, f))
            };
        }
        let _ = write!(b, "{v} = cognate_row; ");
    }
    if let Some(raw) = &d.created_raw {
        let _ = write!(
            b,
            "let {} = {}; ",
            crate::body::app::RAW_ATTRIBUTES,
            super::expr(raw)
        );
    }
    b.push_str(&hooks(&d.connection, &d.on_created));
    b.push_str("} ");
    b.push_str(&hooks(&d.connection, &d.on_saved));
    let code = on_connection(&d.connection, b, false);
    let _ = writeln!(s, "{ind}{}", code.trim_end());
}

/// `$m->update([...])` with Eloquent's change check: the values, then the update when one
/// changed.
#[allow(clippy::too_many_arguments)]
pub fn fill(
    s: &mut String,
    var: &str,
    model: &str,
    sets: &[(String, E, Cmp)],
    touch: &Option<E>,
    on_updated: &[E],
    changes: &Option<E>,
    ind: &str,
) {
    let v = names::ident(var);
    let _ = writeln!(s, "{ind}{{");
    for (i, (_, e, _)) in sets.iter().enumerate() {
        let _ = writeln!(s, "{ind}    let cognate_v{i} = {};", top(e));
    }
    let dirty: Vec<String> = sets
        .iter()
        .enumerate()
        .map(|(i, (f, e, c))| fill_differs(e, &format!("cognate_v{i}"), &format!("{v}.{f}"), *c))
        .collect();
    let dirty = match changes {
        Some(_) => dirty_flags(s, &dirty, &format!("{ind}    ")),
        None => dirty,
    };
    let _ = writeln!(s, "{ind}    if {} {{", dirty.join(" || "));
    let mut parts: Vec<_> = sets
        .iter()
        .enumerate()
        .map(|(i, (f, _, _))| {
            let check = (sets.len() > 1).then(|| dirty[i].clone());
            (f.clone(), format!("cognate_v{i}.clone()"), check)
        })
        .collect();
    if let Some(t) = touch {
        let _ = writeln!(s, "{ind}        let cognate_now = {};", top(t));
        if changes.is_some() {
            let _ = writeln!(s, "{ind}        {}", touched(&v, t));
        }
        parts.push(stamp(&v, t));
    }
    for line in write_row(model, &v, &parts) {
        let _ = writeln!(s, "{ind}        {line}");
    }
    for (i, (f, _, _)) in sets.iter().enumerate() {
        let _ = writeln!(s, "{ind}        {v}.{f} = cognate_v{i};");
    }
    if touch.is_some() {
        let _ = writeln!(s, "{ind}        {v}.updated_at = cognate_now;");
    }
    if let Some(c) = changes {
        let _ = writeln!(s, "{ind}        {}", bind_changes(c));
    }
    for e in on_updated {
        let _ = writeln!(s, "{ind}        let _ = {};", top(e));
    }
    if sets.iter().any(|(_, _, c)| c.shown()) {
        let _ = writeln!(s, "{ind}    }} else {{");
        for (i, (f, _, c)) in sets.iter().enumerate() {
            if c.shown() {
                let _ = writeln!(s, "{ind}        {v}.{f} = cognate_v{i};");
            }
        }
    }
    let _ = writeln!(s, "{ind}    }}");
    let _ = writeln!(s, "{ind}}}");
}

/// [`fill`] with keys the request may have left out (`sent`): those neither count as changed nor
/// are written.
#[allow(clippy::too_many_arguments)]
pub fn fill_sent(
    s: &mut String,
    var: &str,
    model: &str,
    sets: &[(String, E, Cmp)],
    sent: &[(String, E)],
    touch: &Option<E>,
    on_updated: &[E],
    ind: &str,
) {
    let v = names::ident(var);
    let _ = writeln!(s, "{ind}{{");
    let mut dirty: Vec<String> = Vec::new();
    for (i, (f, e, c)) in sets.iter().enumerate() {
        match sent.iter().find(|(x, _)| x == f) {
            Some((_, has)) => {
                // Set when a column before it changed.
                let changed = crate::body::app::fill_changed(has)
                    .and_then(|of| sets[..i].iter().position(|(x, _, _)| x == of));
                let has = match changed {
                    Some(at) => dirty[at].clone(),
                    None => top(has),
                };
                let _ = writeln!(
                    s,
                    "{ind}    let cognate_v{i} = if {has} {{ Some({}) }} else {{ None }};",
                    top(e)
                );
                dirty.push(if *c == Cmp::Sent {
                    let changed = fill_differs(e, "", &format!("{v}.{f}"), *c);
                    format!("(cognate_v{i}.is_some() && {changed})")
                } else {
                    format!(
                        "cognate_v{i}.clone().is_some_and(|cognate_v| {})",
                        differs("cognate_v", &format!("{v}.{f}"), *c)
                    )
                });
            }
            None => {
                let _ = writeln!(s, "{ind}    let cognate_v{i} = {};", top(e));
                dirty.push(fill_differs(
                    e,
                    &format!("cognate_v{i}"),
                    &format!("{v}.{f}"),
                    *c,
                ));
            }
        }
    }
    let _ = writeln!(s, "{ind}    if {} {{", dirty.join(" || "));
    let _ = writeln!(
        s,
        "{ind}        let mut cognate_update = {}.update();",
        row_of(model, &v)
    );
    for (i, (f, e, c)) in sets.iter().enumerate() {
        let others = sets.len() > 1;
        if sent.iter().any(|(x, _)| x == f) {
            let check = if others {
                let original = format!("{v}.{f}");
                format!(
                    " && {}",
                    fill_differs(e, "cognate_v.clone()", &original, *c)
                )
            } else {
                String::new()
            };
            let _ = writeln!(
                s,
                "{ind}        if let Some(cognate_v) = &cognate_v{i}{check} {{ cognate_update = cognate_update.{f}(cognate_v.clone()); }}"
            );
        } else {
            let set = format!("cognate_update = cognate_update.{f}(cognate_v{i}.clone());");
            let set = if others {
                format!("if {} {{ {set} }}", dirty[i])
            } else {
                set
            };
            let _ = writeln!(s, "{ind}        {set}");
        }
    }
    if let Some(t) = touch {
        let _ = writeln!(s, "{ind}        let cognate_now = {};", top(t));
        let _ = writeln!(
            s,
            "{ind}        cognate_update = cognate_update.updated_at({});",
            stamp(&v, t).1
        );
    }
    let _ = writeln!(s, "{ind}        cognate_update.await?;");
    for (i, (f, _, _)) in sets.iter().enumerate() {
        if sent.iter().any(|(x, _)| x == f) {
            let _ = writeln!(
                s,
                "{ind}        if let Some(cognate_v) = cognate_v{i} {{ {v}.{f} = cognate_v; }}"
            );
        } else {
            let _ = writeln!(s, "{ind}        {v}.{f} = cognate_v{i};");
        }
    }
    if touch.is_some() {
        let _ = writeln!(s, "{ind}        {v}.updated_at = cognate_now;");
    }
    for e in on_updated {
        let _ = writeln!(s, "{ind}        let _ = {};", top(e));
    }
    if sets.iter().any(|(_, _, c)| c.shown()) {
        let _ = writeln!(s, "{ind}    }} else {{");
        for (i, (f, _, c)) in sets.iter().enumerate() {
            if !c.shown() {
                continue;
            }
            let _ = if sent.iter().any(|(x, _)| x == f) {
                writeln!(
                    s,
                    "{ind}        if let Some(cognate_v) = cognate_v{i} {{ {v}.{f} = cognate_v; }}"
                )
            } else {
                writeln!(s, "{ind}        {v}.{f} = cognate_v{i};")
            };
        }
    }
    let _ = writeln!(s, "{ind}    }}");
    let _ = writeln!(s, "{ind}}}");
}
