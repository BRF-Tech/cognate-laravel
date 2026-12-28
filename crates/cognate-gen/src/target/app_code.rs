//! The app-level constructs (`body_app.rs`) as laravel-rust 0.1.5 code: `src/app_code.rs` (the
//! app's own methods handlers call), `src/php.rs` (PHP's semantics on JSON values), and the
//! expressions and statements bodies use.

use std::fmt::Write as _;

use super::{HEADER, expr, json, not_translated, own_stmts, rust_ty, stmt, top};
use crate::body::app::{LoadPath, When};
use crate::body::{AppE, AppFn, AppQuery, AppS, ColTy, E, FIND_KEY, QEnd, Ty};
use crate::ir::{App, FieldType, RelationKind};
use crate::names::{self, string_literal as lit};

/// Runtime operations that can fail (PHP throws): the call ends with `?`.
const FALLIBLE: &[&str] = &[
    "int_passed",
    "sent",
    "tiny_read",
    "opt_tiny_read",
    "fits_decimal",
    "opt_fits_decimal",
    "decimal_sent",
    "opt_decimal_sent",
    "float_sent",
    "opt_float_sent",
    "fits_char",
    "opt_fits_char",
    "config_json",
    "int_from_text",
    "opt_int_from_text",
    "bind_int",
    "bind_opt_int",
    "bind_text",
    "bind_opt_text",
    "sent_int",
    "sent_opt_int",
    "sent_text",
    "sent_opt_text",
    "sent_bool",
    "sent_opt_bool",
    "input_text_or",
    "strict_text",
    "strict_opt_text",
    "loose_text",
    "loose_opt_text",
    "in_array_strict",
    "in_array_loose",
    "json_union",
    "random_hex",
    "to_i32",
    "to_i16",
    "encrypt",
    "must",
    "must_some",
    "decrypt",
    "decrypt_opt",
    "int_key",
    "key_text",
    "text_int_key",
    "where_opt_text",
    "where_opt_int",
    "where_opt_int_text",
    "date_from_text",
    "opt_date_from_text",
    "date_cast_from_text",
    "opt_date_cast_from_text",
    "uncast_time_text",
    "opt_uncast_time_text",
    "json_get_key",
    "json_text",
    "trans_text",
    "json_index",
    "implode",
    "route_int",
    "opt_route_int",
    "json_int",
    "input_integer",
    "float_text",
    "opt_float_text",
    "ids_fit",
    "password_fits",
    "hashed_fits",
    "opt_hashed_fits",
];

const REFRESH: &str = "crate::models::cognate_refresh_";

/// The text of a literal argument.
fn literal(e: &E) -> &str {
    match e {
        E::Str(s) => s,
        _ => unreachable!("a literal argument"),
    }
}

/// An expression whose value the statement drops: a write of many rows doesn't count them.
fn effect(e: &E) -> String {
    match e {
        E::App(a) => match &**a {
            AppE::Query(q) => query_counted(q, false),
            AppE::Php {
                op: "pivot_detach",
                args,
            } => join_table_call("pivot_detach", args, false),
            _ => top(e),
        },
        _ => top(e),
    }
}

/// `attach()`, `detach()`, `sync()` and `toggle()` of a many-to-many relation (`body_pivot.rs`).
/// `counted`: something reads how many rows `detach()` deleted.
fn join_table_call(op: &str, args: &[E], counted: bool) -> String {
    let [table, own, related, created, updated, key, ids] = args else {
        unreachable!("a join table, a key and ids");
    };
    let stamp = |e: &E| match literal(e) {
        "" => "None".to_owned(),
        column => format!("Some({})", lit(column)),
    };
    let call = match op {
        "pivot_attach" => "attach",
        "pivot_detach" => "detach",
        "pivot_toggle" => "toggle",
        _ => "sync",
    };
    let keep = match op {
        "pivot_sync" => ", false",
        "pivot_keep" => ", true",
        "pivot_detach" if counted => ", true",
        "pivot_detach" => ", false",
        _ => "",
    };
    format!(
        "crate::php::JoinTable {{ table: {}, own: {}, related: {}, created_at: {}, updated_at: {} }}.{call}({}, {}{keep}).await?",
        lit(literal(table)),
        lit(literal(own)),
        lit(literal(related)),
        stamp(created),
        stamp(updated),
        expr(key),
        expr(ids),
    )
}

/// A model's JSON with the `pivot`s it shows (`T::pivots_shown`).
fn with_pivots(args: &[E]) -> String {
    let list = |e: &E| {
        let names: Vec<String> = literal(e)
            .split(',')
            .filter(|n| !n.is_empty())
            .map(lit)
            .collect();
        format!("&[{}]", names.join(", "))
    };
    let at: Vec<String> = args[1..]
        .chunks(7)
        .map(|p| {
            format!(
                "crate::php::PivotAt {{ path: {}, own: ({}, {}), related: ({}, {}), name: {}, relations: {} }}",
                list(&p[0]),
                lit(literal(&p[1])),
                lit(literal(&p[2])),
                lit(literal(&p[3])),
                lit(literal(&p[4])),
                lit(literal(&p[5])),
                list(&p[6]),
            )
        })
        .collect();
    format!(
        "crate::php::with_pivots({}, &[{}])",
        json(&args[0]),
        at.join(", ")
    )
}

/// Emit one helper per model that a generated body refreshes. Only the Rust
/// target knows the relation fields and the methods its model derive adds.
pub(super) fn refresh_helpers(s: &mut String, app: &App, files: &[super::OutFile]) {
    let used: std::collections::BTreeSet<_> = files
        .iter()
        .filter(|f| f.path.starts_with("src/") && f.path.ends_with(".rs"))
        .flat_map(|f| f.contents.lines())
        .filter_map(|line| {
            line.trim_start()
                .strip_prefix(REFRESH)?
                .split_once("(&mut ")
        })
        .map(|(name, _)| name)
        .collect();
    for m in &app.models {
        let suffix = names::ident(&m.name);
        if !used.contains(suffix.as_str()) {
            continue;
        }
        let _ = writeln!(
            s,
            "\n/// Refresh the row on its writer, then reload its relations with ordinary reads.\npub(crate) async fn cognate_refresh_{suffix}(model: &mut {}) -> laravel::Result<()> {{",
            m.name
        );
        let mutable = if m.relations.is_empty() { "" } else { "mut " };
        let _ = writeln!(
            s,
            "    let {mutable}row = {};",
            found_or_missing("model.fresh().await?", &m.class, false)
        );
        for r in &m.relations {
            let _ = writeln!(
                s,
                "    if model.{}.is_loaded() {{\n        row.load({}::{}).await?;\n    }}",
                r.field, m.name, r.field
            );
        }
        s.push_str("    *model = row;\n    Ok(())\n}\n");
    }
}
/// `src/app_code.rs`: one function per translated PHP method.
pub fn module(app: &App) -> String {
    let mut s = format!(
        "{HEADER}\n//! The app's own methods the handlers call (controller helpers, models' static methods and\n//! scopes, services that use Eloquent), translated by the handler rules: one function per PHP\n//! method, called where PHP calls it.\n\n#![allow(unused_imports, unused_variables, unused_mut, unused_assignments, clippy::all)]\n\nuse laravel::prelude::*;\n\nuse crate::models::*;\n"
    );
    // The app's value classes that hold models (`body_app.rs` `RecordDef`).
    for r in &app.records {
        let _ = writeln!(
            s,
            "\n/// PHP: `{}`: a value object that holds models (its constructor promotes them).\n#[derive(Debug, Clone)]\npub struct {} {{",
            r.fqn, r.name
        );
        for f in &r.fields {
            let _ = writeln!(s, "    pub {}: {},", f.rust, rust_ty(&f.ty));
        }
        s.push_str("}\n");
    }
    for f in &app.app_fns {
        let Ok(stmts) = &f.body else {
            continue;
        };
        s.push('\n');
        let _ = writeln!(s, "/// PHP: `{}` ({}).", f.key, f.source);
        let mut params = Vec::new();
        if f.request.is_some() {
            // `mut`: the body reborrows it (`&mut request`), also inside a tenant's `async move`
            // block, which captures the binding as it is declared.
            params.push("#[allow(unused_mut)] mut request: &mut laravel::http::Request".to_owned());
        }
        if f.locale {
            params.push(format!("{}: &crate::lang::Locale", crate::body::LOCALE_VAR));
        }
        for p in f.params.iter().filter(|p| !p.request) {
            // A model the function writes is the caller's (PHP passes the object): `&mut`.
            let amp = if p.by_ref { "&mut " } else { "" };
            params.push(format!(
                "mut {}: {amp}{}",
                names::ident(&p.name),
                rust_ty(&p.ty)
            ));
        }
        let ret = match &f.ret {
            Ty::Null => "()".to_owned(),
            other => rust_ty(other),
        };
        let _ = writeln!(
            s,
            "pub async fn {}({}) -> laravel::Result<{ret}> {{",
            f.rust,
            params.join(", ")
        );
        own_stmts(&mut s, stmts, 1, false);
        s.push_str("}\n");
    }
    super::import_php_json(s, "use crate::models::*;\n")
}

/// A call of a translated function.
fn call(f: &AppFn) -> String {
    f.rust.clone()
}

/// An app-level statement.
pub fn app_stmt(s: &mut String, st: &AppS, depth: usize) {
    let ind = "    ".repeat(depth);
    match st {
        AppS::Throw(e) => {
            let _ = writeln!(s, "{ind}return Err({});", top(e));
        }
        AppS::Return(e) => {
            let _ = writeln!(s, "{ind}return Ok({});", top(e));
        }
        AppS::MergeInput(e) => {
            // Evaluate every right-hand side before changing the request.
            let _ = writeln!(s, "{ind}let cognate_merge = {};", expr(e));
            let _ = writeln!(
                s,
                "{ind}crate::http::php_input::merge(&mut request, cognate_merge)?;"
            );
        }
        AppS::SetRequestLocale(e) => {
            let _ = writeln!(
                s,
                "{ind}crate::lang::set_locale(&mut request, &{})?;",
                expr(e)
            );
        }
        AppS::ReturnResponse(e) => {
            let _ = writeln!(s, "{ind}return Ok({});", super::response(e));
        }
        AppS::ReturnVoid => {
            let _ = writeln!(s, "{ind}return Ok(());");
        }
        AppS::Effect(e) => {
            let _ = writeln!(s, "{ind}let _ = {};", effect(e));
        }
        AppS::JsonSet { var, keys, value } => {
            let keys: Vec<String> = keys
                .iter()
                .map(|k| match k {
                    Some(k) => format!("Some({})", json(k)),
                    None => "None".to_owned(),
                })
                .collect();
            let _ = writeln!(
                s,
                "{ind}crate::php::json_set(&mut {}, vec![{}], {})?;",
                names::ident(var),
                keys.join(", "),
                json(value)
            );
        }
        AppS::Declare { name, ty, mutable } => {
            let _ = writeln!(
                s,
                "{ind}let {}{}: {};",
                if *mutable { "mut " } else { "" },
                names::ident(name),
                rust_ty(ty)
            );
        }
        AppS::Write { var, model, sets } => {
            let var = names::ident(var);
            let values: Vec<(String, String)> = sets
                .iter()
                .filter(|(_, op, _)| *op == "=")
                .map(|(f, _, v)| (f.clone(), top(v)))
                .collect();
            let row_only: Vec<(String, String)> = sets
                .iter()
                .filter(|(_, op, _)| *op == crate::body::app::ROW_ONLY)
                .map(|(f, _, v)| (f.clone(), top(v)))
                .collect();
            let arith: Vec<(String, &str, String)> = sets
                .iter()
                .filter(|(_, op, _)| *op != "=" && *op != crate::body::app::ROW_ONLY)
                .map(|(f, op, v)| (f.clone(), *op, top(v)))
                .collect();
            super::keyed_update(s, &var, model, &values, &row_only, &arith, &ind);
        }
        AppS::Transaction {
            bind,
            assign,
            mutable,
            ret,
            body,
            falls_through,
            tenant,
        } => {
            let head = match bind {
                Some(n) if *assign => format!("{} = ", names::ident(n)),
                Some(n) => format!(
                    "let {}{} = ",
                    if *mutable { "mut " } else { "" },
                    names::ident(n)
                ),
                None if *ret != Ty::Null => "let _ = ".to_owned(),
                None => String::new(),
            };
            let ty = match ret {
                Ty::Null => "()".to_owned(),
                other => rust_ty(other),
            };
            match tenant {
                // stancl/tenancy's `tenancy()->central()` (v0.11): the block runs outside the
                // tenant, on the central connection (`crate::bridge::central`).
                Some(E::Console(c)) if matches!(**c, crate::body::console::ConsoleE::Central) => {
                    let _ = writeln!(s, "{ind}{head}crate::bridge::central::<{ty}, _>(async {{");
                }
                // `Cache::remember*()` on the PHP app's own store (v0.12): the block runs on a miss
                // and its value is stored (`crate::php_cache::remember`).
                Some(E::Console(c))
                    if matches!(**c, crate::body::console::ConsoleE::CacheRemember { .. }) =>
                {
                    let crate::body::console::ConsoleE::CacheRemember {
                        key,
                        ttl,
                        function,
                        returns,
                        strict,
                    } = &**c
                    else {
                        unreachable!("matched above")
                    };
                    let ttl = match ttl {
                        Some(t) => format!("crate::php_cache::Ttl::Seconds({})", expr(t)),
                        None => "crate::php_cache::Ttl::Forever".to_owned(),
                    };
                    let _ = writeln!(
                        s,
                        "{ind}{head}crate::php_cache::remember::<{ty}, _>(&{}, {ttl}, crate::php_cache::Returns {{ function: {}, ty: {}, strict: {strict} }}, async || -> laravel::Result<{ty}> {{",
                        super::console::key_of(key),
                        lit(function),
                        lit(returns)
                    );
                }
                // stancl/tenancy's `TenantRun::run`: the block runs in the tenant, with the
                // tenant's connection for its queries (`crate::bridge::run_in`).
                Some(t) => {
                    let _ = writeln!(
                        s,
                        "{ind}{head}crate::bridge::run_in::<{ty}, _>(&({}).id.to_string(), async {{",
                        expr(t)
                    );
                }
                // The callback's queries on the default connection join the transaction
                // (laravel-rust-database 0.1.5 `src/db/transaction.rs`, `run_once`).
                None => {
                    let _ = writeln!(
                        s,
                        "{ind}{head}laravel::db::transaction(async |_cognate_tx| -> laravel::Result<{ty}> {{"
                    );
                }
            }
            // The transaction machinery holds its callback across several awaits. Keep
            // the potentially large service body behind a pointer at that boundary.
            let nested = tenant.is_none();
            if nested {
                let _ = writeln!(s, "{ind}    Box::pin(async {{");
            }
            for b in body {
                stmt(s, b, depth + 1 + usize::from(nested));
            }
            if *falls_through {
                let indent = if nested { "        " } else { "    " };
                let _ = writeln!(s, "{ind}{indent}Ok(())");
            }
            if nested {
                let _ = writeln!(s, "{ind}    }}).await");
            }
            // What an after-commit job throws leaves PHP's `DB::transaction()` as it was thrown.
            // `$tenant->run()` isn't a transaction.
            let committed = match tenant {
                Some(_) => "",
                None => ".map_err(crate::errors::Exception::committed)",
            };
            let _ = writeln!(s, "{ind}}})\n{ind}.await{committed}?;");
        }
        AppS::Snapshot { var, field } => {
            let v = names::ident(var);
            let _ = writeln!(s, "{ind}let cognate_was_{v}_{field} = {v}.{field}.clone();");
        }
        AppS::SetField {
            var,
            field,
            op,
            value,
        } => {
            let var = names::ident(var);
            let value = top(value);
            let value = match *op {
                "+=" => format!("crate::php::column_add({var}.{field}, {value})?"),
                "-=" => format!("crate::php::column_sub({var}.{field}, {value})?"),
                "+=!" => format!("crate::php::saved_sum({var}.{field}, {value}, false)?"),
                "-=!" => format!("crate::php::saved_sum({var}.{field}, {value}, true)?"),
                _ => value,
            };
            let _ = writeln!(s, "{ind}{var}.{field} = {value};");
        }
        AppS::Save {
            var,
            model,
            fields,
            touch,
            on_updated,
            changes,
        } => {
            // Eloquent's `save()`: only when an attribute differs from its original
            // (`isDirty()`), the changed ones and `updated_at` (`performUpdate`), then the
            // `updated` observers.
            let v = names::ident(var);
            let dirty: Vec<String> = fields
                .iter()
                .map(|(f, c)| {
                    super::upsert::differs(&format!("{v}.{f}"), &format!("cognate_was_{v}_{f}"), *c)
                })
                .collect();
            // `getChanges()` for the `updated` observers (v0.12): a flag per compared field.
            let dirty = match changes {
                Some(_) => super::upsert::dirty_flags(s, &dirty, &ind),
                None => dirty,
            };
            let _ = writeln!(s, "{ind}if {} {{", dirty.join(" || "));
            let mut sets: Vec<_> = fields
                .iter()
                .zip(&dirty)
                .map(|((f, _), d)| {
                    let check = (fields.len() > 1).then(|| d.clone());
                    (f.clone(), format!("{v}.{f}.clone()"), check)
                })
                .collect();
            if let Some(now) = touch {
                let _ = writeln!(s, "{ind}    let cognate_now = {};", top(now));
                if changes.is_some() {
                    let _ = writeln!(s, "{ind}    {}", super::upsert::touched(&v, now));
                }
                sets.push(super::upsert::stamp(&v, now));
            }
            for line in super::upsert::write_row(model, &v, &sets) {
                let _ = writeln!(s, "{ind}    {line}");
            }
            if touch.is_some() {
                let _ = writeln!(s, "{ind}    {v}.updated_at = cognate_now;");
            }
            if let Some(c) = changes {
                let _ = writeln!(s, "{ind}    {}", super::upsert::bind_changes(c));
            }
            for e in on_updated {
                let _ = writeln!(s, "{ind}    let _ = {};", top(e));
            }
            let _ = writeln!(s, "{ind}}}");
        }
        AppS::Fill {
            var,
            model,
            sets,
            touch,
            on_updated,
            changes,
            sent,
            ..
        } if !sent.is_empty() => {
            let _ = changes;
            super::upsert::fill_sent(s, var, model, sets, sent, touch, on_updated, &ind)
        }
        AppS::Fill {
            var,
            model,
            sets,
            touch,
            on_updated,
            changes,
            ..
        } => super::upsert::fill(s, var, model, sets, touch, on_updated, changes, &ind),
        AppS::DraftNew(d) => super::upsert::draft_new(s, d, &ind),
        AppS::DraftSave(d) => super::upsert::draft_save(s, d, &ind),
        AppS::Refresh { var, model, .. } => {
            let v = names::ident(var);
            let suffix = names::ident(model);
            let _ = writeln!(s, "{ind}{REFRESH}{suffix}(&mut {v}).await?;");
        }
        AppS::LetCreated {
            name,
            value,
            mutable,
        } => {
            let n = names::ident(name);
            let m = if *mutable { "mut " } else { "" };
            match value {
                E::App(a) => match &**a {
                    // The block gives the model and whether it created it.
                    AppE::Upsert(u) => {
                        let _ = writeln!(
                            s,
                            "{ind}let ({m}{n}, cognate_created_{n}) = {};",
                            super::upsert::upsert(u)
                        );
                    }
                    AppE::Create { .. } => {
                        let _ = writeln!(s, "{ind}let {m}{n} = {};", top(value));
                        let _ = writeln!(s, "{ind}let cognate_created_{n} = true;");
                    }
                    _ => {
                        let _ = writeln!(s, "{ind}let {m}{n} = {};", top(value));
                    }
                },
                _ => {
                    let _ = writeln!(s, "{ind}let {m}{n} = {};", top(value));
                }
            }
        }
        AppS::Dispatch {
            path,
            fields,
            after_commit,
            connection,
            queue,
            site,
            tenant,
        } => {
            let mut parts: Vec<String> = fields
                .iter()
                .map(|(f, v)| format!("{f}: {}", top(v)))
                .collect();
            // stancl's `QueueTenancyBootstrapper`: the tenant the job is dispatched in, if any.
            if *tenant {
                parts.push("tenant_id: crate::bridge::current_tenant()".to_owned());
            }
            let job = if parts.is_empty() {
                format!("{path} {{}}")
            } else {
                format!("{path} {{ {} }}", parts.join(", "))
            };
            let after = match after_commit {
                Some(b) => format!("Some({b})"),
                None => "None".to_owned(),
            };
            let opt = |o: &Option<String>| match o {
                Some(v) => format!("Some({})", lit(v)),
                None => "None".to_owned(),
            };
            let _ = writeln!(
                s,
                "{ind}crate::queueing::dispatch({job}, {after}, {}, {}, {}).await?;",
                opt(connection),
                opt(queue),
                lit(site)
            );
        }
        AppS::InTenant { tenant, body } => {
            let _ = writeln!(
                s,
                "{ind}let (cognate_tenant, cognate_connection) = crate::bridge::tenant(&({}).id.to_string()).await?;",
                expr(tenant)
            );
            let _ = writeln!(
                s,
                "{ind}return crate::bridge::in_tenant(cognate_tenant, cognate_connection, async move {{"
            );
            for b in body {
                stmt(s, b, depth + 1);
            }
            let _ = writeln!(s, "{ind}}})\n{ind}.await;");
        }
        AppS::Try(t) => try_stmt(s, t, depth),
        AppS::MustSome { var, method, body } => {
            let v = names::ident(var);
            let _ = writeln!(s, "{ind}match {v}.as_mut() {{\n{ind}    Some({v}) => {{");
            for st in body {
                stmt(s, st, depth + 2);
            }
            let _ = writeln!(
                s,
                "{ind}    }}\n{ind}    None => return Err(crate::php::must_some::<()>(None, {}).unwrap_err()),\n{ind}}}",
                lit(method)
            );
        }
        AppS::While { cond, body } => {
            let _ = writeln!(s, "{ind}while {} {{", bare(&expr(cond)));
            for b in body {
                stmt(s, b, depth + 1);
            }
            let _ = writeln!(s, "{ind}}}");
        }
        AppS::ForEachJson(l) => {
            let _ = writeln!(
                s,
                "{ind}for (cognate_key, cognate_item) in crate::php::foreach_entries(&{})? {{",
                expr(&l.iter)
            );
            match &l.key {
                Some(k) => {
                    let _ = writeln!(
                        s,
                        "{ind}    #[allow(unused_mut, unused_variables)]\n{ind}    let mut {k} = cognate_key;"
                    );
                }
                None => {
                    let _ = writeln!(s, "{ind}    let _ = cognate_key;");
                }
            }
            let _ = writeln!(
                s,
                "{ind}    #[allow(unused_mut, unused_variables)]\n{ind}    let mut {} = cognate_item;",
                l.value
            );
            for b in &l.body {
                stmt(s, b, depth + 1);
            }
            let _ = writeln!(s, "{ind}}}");
        }
    }
}

/// `try { .. } catch (..) { .. }`: the block runs in an `async` block whose error is what it
/// threw; the catches test PHP's view of it in order (every catch ends by throwing or returning);
/// an error none takes goes on up as it came. The variables the block declares come out of it.
fn try_stmt(s: &mut String, t: &crate::body::try_::TryS, depth: usize) {
    let ind = "    ".repeat(depth);
    let names: Vec<String> = t.declared.iter().map(|(n, _)| n.clone()).collect();
    let (pattern, tuple) = match names.as_slice() {
        [] => ("()".to_owned(), "()".to_owned()),
        [one] => (format!("(mut {one},)"), format!("({one},)")),
        many => (
            format!(
                "({})",
                many.iter()
                    .map(|n| format!("mut {n}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            format!("({})", many.join(", ")),
        ),
    };
    let err = &t.error;
    let _ = writeln!(
        s,
        "{ind}#[allow(unused_mut)]\n{ind}let {pattern} = match async {{"
    );
    for b in &t.body {
        stmt(s, b, depth + 1);
    }
    let _ = writeln!(
        s,
        "{ind}    Ok::<_, laravel::Error>({tuple})\n{ind}}}\n{ind}.await\n{ind}{{\n{ind}    Ok(cognate_value) => cognate_value,\n{ind}    Err({err}) => {{"
    );
    let models: Vec<String> = t
        .models
        .iter()
        .map(|(rust, php)| format!("({}, {})", lit(rust), lit(php)))
        .collect();
    let _ = writeln!(
        s,
        "{ind}        let cognate_caught = crate::errors::Exception::caught(&{err}, &[{}]);",
        models.join(", ")
    );
    for c in &t.catches {
        if c.foreign_fails_closed {
            // An error the generated code didn't raise as PHP's (`Exception::raised_as_php`: a
            // database error the runtime doesn't model) may be what this catch names in PHP: 501
            // (`body_try.rs`), as an error no catch takes.
            let _ = writeln!(
                s,
                "{ind}        if !crate::errors::Exception::raised_as_php(&{err}, &cognate_caught) {{\n{ind}            return Err(crate::errors::Exception::not_raised_as_php());\n{ind}        }}"
            );
        }
        let cond: Vec<String> = c
            .classes
            .iter()
            .map(|class| format!("cognate_caught.is({})", lit(class)))
            .collect();
        let _ = writeln!(s, "{ind}        if {} {{", cond.join(" || "));
        if let Some(v) = &c.var {
            let _ = writeln!(
                s,
                "{ind}            #[allow(unused_variables)]\n{ind}            let {v} = cognate_caught.clone();"
            );
        }
        for b in &c.body {
            stmt(s, b, depth + 3);
        }
        let _ = writeln!(s, "{ind}        }}");
    }
    let _ = writeln!(s, "{ind}        return Err({err});\n{ind}    }}\n{ind}}};");
}

/// An exception as a value (`body_try.rs`).
fn exc_expr(e: &crate::body::try_::ExcE) -> String {
    use crate::body::try_::ExcE;
    match e {
        ExcE::New {
            classes,
            message,
            props,
            raise,
        } => {
            let classes: Vec<String> = classes.iter().map(|c| lit(c)).collect();
            let props: Vec<String> = props
                .iter()
                .map(|(name, v)| format!("({}, {})", lit(name), top(v)))
                .collect();
            format!(
                "crate::errors::Exception::{}(&[{}], {}, vec![{}])",
                if *raise { "app" } else { "value" },
                classes.join(", "),
                top(message),
                props.join(", ")
            )
        }
        ExcE::Raise(x) => format!("({}).raise()", top(x)),
        ExcE::Message(x) => format!("({}).message.clone()", expr(x)),
        ExcE::Prop { of, name, int } => format!(
            "({}).prop_{}({})",
            expr(of),
            if *int { "int" } else { "str" },
            lit(name)
        ),
        ExcE::Is { of, class } => format!("({}).is({})", expr(of), lit(class)),
    }
}

/// The future of a call of a translated function (`AppE::Call`), not awaited: what
/// `crate::bridge::keep_tenant` runs for a call that may start a tenant (app-fn-tenant, `own_stmts`).
pub fn tenant_future(e: &AppE) -> String {
    let AppE::Call {
        function,
        args,
        request,
        locale,
        ..
    } = e
    else {
        return format!("async {{ Ok::<_, laravel::Error>({}) }}", app_expr(e));
    };
    let mut a = Vec::new();
    if request.is_some() {
        a.push("&mut request".to_owned());
    }
    if *locale {
        a.push(format!("&{}", crate::body::LOCALE_VAR));
    }
    let by_ref = args
        .iter()
        .any(|x| matches!(x, E::App(b) if matches!(&**b, AppE::RefMut { .. })));
    if !by_ref {
        a.extend(args.iter().map(expr));
        return format!("crate::app_code::{function}({})", a.join(", "));
    }
    // As `app_expr`: the other arguments first, then the call with the model borrowed.
    let mut lets = String::new();
    for (i, x) in args.iter().enumerate() {
        if matches!(x, E::App(b) if matches!(&**b, AppE::RefMut { .. })) {
            a.push(expr(x));
        } else {
            let _ = write!(lets, "let cognate_arg{i} = {}; ", top(x));
            a.push(format!("cognate_arg{i}"));
        }
    }
    format!(
        "async {{ {lets}crate::app_code::{function}({}).await }}",
        a.join(", ")
    )
}

/// An app-level expression.
pub fn app_expr(e: &AppE) -> String {
    match e {
        AppE::Call {
            function,
            args,
            request,
            locale,
            tenant: _,
        } => {
            let mut a = Vec::new();
            if request.is_some() {
                a.push("&mut request".to_owned());
            }
            if *locale {
                a.push(format!("&{}", crate::body::LOCALE_VAR));
            }
            let by_ref = args
                .iter()
                .any(|x| matches!(x, E::App(b) if matches!(&**b, AppE::RefMut { .. })));
            // Keep each callee's state out of the caller's future. Observer calls can
            // themselves await services, so boxing just the outer handler is too late.
            if !by_ref {
                a.extend(args.iter().map(expr));
                return format!(
                    "Box::pin(crate::app_code::{function}({})).await?",
                    a.join(", ")
                );
            }
            // The other arguments first (they may read the model), then the call with the
            // model borrowed: PHP evaluates them left to right, and a variable has no effect.
            let mut lets = String::new();
            for (i, x) in args.iter().enumerate() {
                if matches!(x, E::App(b) if matches!(&**b, AppE::RefMut { .. })) {
                    a.push(expr(x));
                } else {
                    let _ = write!(lets, "let cognate_arg{i} = {}; ", top(x));
                    a.push(format!("cognate_arg{i}"));
                }
            }
            format!(
                "{{ {lets}Box::pin(crate::app_code::{function}({})).await? }}",
                a.join(", ")
            )
        }
        AppE::Attribute { name, ty } => {
            let rust = crate::body::app::attribute_rust(ty);
            match ty {
                Ty::Json => format!(
                    "crate::http::middleware::attribute::<{rust}>(&request, {}).unwrap_or(serde_json::Value::Null)",
                    lit(name)
                ),
                _ => format!(
                    "crate::http::middleware::attribute::<{rust}>(&request, {})",
                    lit(name)
                ),
            }
        }
        AppE::HasAttribute(name) => {
            format!(
                "crate::http::middleware::has_attribute(&request, {})",
                lit(name)
            )
        }
        // PHP's `validate()` (src/http/rules.rs).
        AppE::Validated { path, ignored } | AppE::ValidatedJson { path, ignored, .. } => {
            let call = |list: &str| {
                format!("crate::http::rules::validate::<{path}>(&mut request, {list}).await?")
            };
            let valid = if ignored.is_empty() {
                call("&[]")
            } else {
                // Read before the request is lent.
                let list: Vec<String> = ignored.iter().map(top).collect();
                format!(
                    "{{ let ignored = [{}]; {} }}",
                    list.join(", "),
                    call("&ignored")
                )
            };
            match e {
                AppE::ValidatedJson { .. } => format!("{valid}.all()?"),
                _ => valid,
            }
        }
        AppE::Upload(u) => {
            let of = expr(&u.of);
            let key = lit(&u.key);
            match &u.store {
                None => format!("{of}.has_file({key})"),
                Some((directory, disk)) => format!(
                    "crate::http::rules::store_file({of}.file({key})?, &({}), &crate::http::rules::Disk {{ root: {}, public: {:?} }}).await?",
                    expr(directory),
                    lit(&disk.root),
                    disk.public
                ),
            }
        }
        AppE::ValidatedPick { of, keys } => {
            let keys: Vec<String> = keys.iter().map(|k| lit(k)).collect();
            format!("{}.only(&[{}])?", expr(of), keys.join(", "))
        }
        AppE::NoneOf(_) => "None".to_owned(),
        AppE::PhpGuard { guard, ask } => {
            let user = format!(
                "crate::bridge::php_user_on(&request, {}).await?",
                lit(guard)
            );
            match *ask {
                "guest" => format!("{user}.is_none()"),
                "id" => format!("{user}.map(|user| user.id).unwrap_or(serde_json::Value::Null)"),
                _ => format!("{user}.is_some()"),
            }
        }
        AppE::Login(l) => super::login::expr_of(l),
        AppE::QueryParam(key) => {
            format!(
                "crate::http::middleware::query_text(&request, {})?",
                lit(key)
            )
        }
        AppE::RouteParam(name) => format!("request.route({}).map(str::to_owned)", lit(name)),
        AppE::RouteKey(name) => format!(
            "match request.route({}) {{ Some(text) => text.to_owned(), None => return Err({}) }}",
            lit(name),
            not_translated("the request without the route parameter isn't translated here")
        ),
        AppE::ClientIp => "Some(request.ip().to_string())".to_owned(),
        AppE::Url(path) => format!("laravel::url::to(&{})", expr(path)),
        AppE::Php {
            op: "request_all", ..
        } => "crate::http::php_input::all(&mut request).await?".to_owned(),
        AppE::InputValue(key) => format!(
            "crate::http::middleware::input_value(&mut request, {}).await?",
            lit(key)
        ),
        AppE::PageState {
            total,
            per_page,
            sides,
            query,
            previous,
            next,
        } => format!(
            "{{ let cognate_size = {}; let cognate_total = {}; crate::http::page::state(&mut request, cognate_total, cognate_size, {sides}, {query}, {}, {}).await? }}",
            top(per_page),
            top(total),
            expr(previous),
            expr(next)
        ),
        AppE::Php {
            op: op @ ("page_array" | "page_resource" | "page_view"),
            args,
        } if args.len() == 3 => format!(
            "crate::http::page::{op}({}, {})",
            expr(&args[0]),
            expr(&args[1])
        ),
        AppE::RecordNew { ty, fields } => {
            let fs: Vec<String> = fields
                .iter()
                .map(|(f, v)| format!("{f}: {}", expr(v)))
                .collect();
            format!("{ty} {{ {} }}", fs.join(", "))
        }
        AppE::RecordField { base, field } => format!("({}).{field}.clone()", expr(base)),
        AppE::ClassDispatch { class, iface, arms } => {
            use crate::body::app::DispatchArm;
            let mut s = format!(
                "{{\n        crate::php_rt::set_config(crate::php::php_config());\n        let cognate_class: String = {};\n        let cognate_obj: Box<dyn {}> = match cognate_class.trim_start_matches('\\\\').to_ascii_lowercase().as_str() {{\n",
                expr(class),
                super::services::class_path(iface)
            );
            for (k, arm) in arms {
                match arm {
                    DispatchArm::Build(c) => {
                        let _ = writeln!(
                            s,
                            "            {} => Box::new({}::new().map_err(crate::errors::Exception::php)?),",
                            lit(k),
                            super::services::class_path(c)
                        );
                    }
                    DispatchArm::Fail(class, message) => {
                        let _ = writeln!(
                            s,
                            "            {} => return Err(crate::errors::Exception::php(crate::php_rt::Throwable::new({}, {}))),",
                            lit(k),
                            lit(class),
                            lit(message)
                        );
                    }
                }
            }
            s.push_str("            _ => return Err(crate::errors::Exception::php(crate::php_rt::Throwable::new(\"Illuminate\\\\Contracts\\\\Container\\\\BindingResolutionException\", format!(\"Target class [{}] does not exist.\", cognate_class)))),\n        };\n        cognate_obj\n    }");
            s
        }
        AppE::Booted { class, booted } => format!(
            "{{\n        crate::php_rt::set_config(crate::php::php_config());\n        {}::{}().map_err(crate::errors::Exception::php)?\n    }}",
            super::services::class_path(class),
            if *booted { "cognate_booted" } else { "new" }
        ),
        AppE::Exception(new) => exception_new(new),
        AppE::Rethrow(error) => error.clone(),
        AppE::Exc(x) => exc_expr(x),
        AppE::Coll(c) => match &**c {
            crate::body::loops::CollE::IsEmpty(l) => format!("({}).is_empty()", expr(l)),
            crate::body::loops::CollE::IsNotEmpty(l) => format!("!({}).is_empty()", expr(l)),
            crate::body::loops::CollE::Count(l) => format!("(({}).len() as i64)", expr(l)),
        },
        AppE::ModelColl(op) => model_coll(op),
        AppE::GuardUser {
            guard,
            class,
            in_request,
        } => {
            if *in_request {
                format!(
                    "crate::bridge::php_user_on(&request, {}).await?.map(|data| crate::bridge::GuardUser {{ class: {}, data }})",
                    lit(guard),
                    lit(class)
                )
            } else {
                format!(
                    "crate::bridge::guard_user({}, {}).await?",
                    lit(guard),
                    lit(class)
                )
            }
        }
        AppE::RawAttributes { var, attrs, when } => {
            let v = names::ident(var);
            let parts: Vec<String> = attrs
                .iter()
                .map(|(key, field, kind)| {
                    let value = match *kind {
                        "null" => "serde_json::Value::Null".to_owned(),
                        "text" | "opt_text" => format!("serde_json::json!({v}.{field}.clone())"),
                        "hashed" => format!("serde_json::json!({v}.{field}.as_str())"),
                        "int" | "opt_int" | "bool" | "opt_bool" => {
                            format!("serde_json::json!({v}.{field})")
                        }
                        "time" => format!(
                            "serde_json::json!(crate::clock::php_format(crate::clock::at({v}.{field}), \"Y-m-d H:i:s\"))"
                        ),
                        "opt_time" => format!(
                            "serde_json::json!(crate::clock::at({v}.{field}).map(|t| crate::clock::php_format(t, \"Y-m-d H:i:s\")))"
                        ),
                        "wall" => format!(
                            "serde_json::json!(crate::php::wall_text({v}.{field}))"
                        ),
                        // The value as given (v0.11): `field` names the variable that holds it.
                        "given_json" => format!("{}.clone()", names::ident(field)),
                        // An array cast: PHP holds `json_encode()`'s text (v0.11).
                        "json_cast" => {
                            format!("serde_json::json!({v}.{field}.text())")
                        }
                        "opt_json_cast" => format!(
                            "serde_json::json!({v}.{field}.as_ref().map(crate::php::PhpJson::text))"
                        ),
                        _ => format!(
                            "serde_json::json!({v}.{field}.map(crate::php::wall_text))"
                        ),
                    };
                    let insert = format!("cognate_raw.insert({}.to_owned(), {value});", lit(key));
                    match when.iter().find(|(k, _)| k == key) {
                        Some((_, flag)) => format!("if {flag} {{ {insert} }}"),
                        None => insert,
                    }
                })
                .collect();
            format!(
                "{{ let mut cognate_raw = serde_json::Map::new(); {} serde_json::Value::Object(cognate_raw) }}",
                parts.join(" ")
            )
        }
        AppE::MatchSome {
            var,
            some,
            none,
            truthy_text,
        } => {
            if *truthy_text {
                format!(
                    "match {var}.clone() {{ Some({var}) if crate::php::text_truthy({var}.clone()) => {}, _ => {} }}",
                    top(some),
                    top(none)
                )
            } else {
                format!(
                    "match {var}.clone() {{ Some({var}) => {}, None => {} }}",
                    top(some),
                    top(none)
                )
            }
        }
        AppE::GuardUserGet { of, what, name } => match *what {
            "key" => format!("({}).data.id.clone()", expr(of)),
            "class" => format!("({}).class.to_owned()", expr(of)),
            _ => format!("({}).attribute({})", expr(of), lit(name)),
        },
        // The client's IP of the request a function runs in (`src/request_context.rs`).
        AppE::Php {
            op: "context_ip", ..
        } => "crate::request_context::ip()".to_owned(),
        // A copy of a list variable a loop runs over.
        AppE::Php { op: "cloned", args } if args.len() == 1 => {
            format!("{}.clone()", expr(&args[0]))
        }
        // `$data` of `$data = $request->validate([...])`, as an array.
        AppE::Php {
            op: "valid_all",
            args,
        } if args.len() == 1 => {
            let data = expr(&args[0]);
            format!("{}.all()?", data.strip_suffix(".clone()").unwrap_or(&data))
        }
        // A model field the enclosing `if` checked against null (`T::narrowed_fields`).
        AppE::Php {
            op: "checked",
            args,
        } if args.len() == 1 => {
            format!(
                "({}).expect(\"checked against null above\")",
                expr(&args[0])
            )
        }
        // `ValidationException::withMessages([..])` (v0.12): laravel-rust's `InvalidInput` with
        // the (field, message) pairs in order, as a 422 error.
        AppE::Php {
            op: "validation_error",
            args,
        } => {
            let mut out = String::from(
                "laravel::Error::new(422_u16, laravel::validation::InvalidInput::new()",
            );
            for pair in args.chunks(2) {
                if let [field, message] = pair {
                    let _ = write!(out, ".with({}, {})", expr(field), expr(message));
                }
            }
            out.push(')');
            out
        }
        // `$request->boolean('key')`: a list or an object is false, not an untranslated text.
        AppE::Php {
            op: "filter_bool",
            args,
        } if matches!(args.as_slice(), [E::Input(_)]) => {
            let [E::Input(key)] = args.as_slice() else {
                unreachable!("matched above")
            };
            format!(
                "crate::php::filter_bool(crate::http::middleware::input_scalar(&mut request, {}).await?)",
                lit(key)
            )
        }
        // `(string) $request->query('key', 'default')`.
        AppE::Php {
            op: "query_cast",
            args,
        } => match args.as_slice() {
            [E::App(read), E::Str(default)] => {
                let AppE::QueryParam(key) = &**read else {
                    unreachable!("query_cast takes a read of the query")
                };
                format!(
                    "crate::http::middleware::query_cast(&request, {}, {})?",
                    lit(key),
                    lit(default)
                )
            }
            _ => unreachable!("query_cast takes a read of the query and a text"),
        },
        AppE::Php {
            op: "json_has",
            args,
        } => match args.as_slice() {
            [a, E::Str(k)] => format!("crate::php::json_has(&{}, {})", expr(a), lit(k)),
            _ => unreachable!("json_has takes an array and a key"),
        },
        AppE::Php { op, args } if op.starts_with("pivot_") => join_table_call(op, args, true),
        AppE::Php {
            op: "with_pivots",
            args,
        } => with_pivots(args),
        // A case of a column's enum, as the model's type.
        AppE::Php {
            op: "enum_case",
            args,
        } => match args.as_slice() {
            [E::Str(name), E::Str(case), _] => format!("crate::models::{name}::{case}"),
            _ => unreachable!("enum_case takes an enum, a case and its value"),
        },
        // A conversion for its 501 alone.
        AppE::Php {
            op: "only_stops",
            args,
        } => {
            let call = expr(&args[0]);
            let call = call.strip_suffix('?').unwrap_or(&call);
            if crate::body::casts_query(&args[0]) {
                format!("crate::php::only_stops(async {{ {call} }}.await)?")
            } else {
                format!("crate::php::only_stops({call})?")
            }
        }
        AppE::Php {
            op: "connection_named",
            args,
        } => match args.as_slice() {
            [E::Str(key)] => super::connection(&format!("config:{key}")),
            _ => unreachable!("connection_named takes a setting"),
        },
        AppE::Php {
            op: op @ ("enum_from_text" | "opt_enum_from_text"),
            args,
        } => match args.as_slice() {
            [text, E::Str(name)] => {
                format!("crate::php::{op}::<crate::models::{name}>({})?", expr(text))
            }
            _ => unreachable!("{op} takes text and an enum"),
        },
        AppE::Php {
            op: op @ ("hash_make" | "hash_check"),
            args,
        } => {
            let a: Vec<String> = args.iter().map(expr).collect();
            format!("crate::php::{op}({}).await?", a.join(", "))
        }
        AppE::Php {
            op: "load_order",
            args,
        } => match args.as_slice() {
            [value, E::Str(paths)] => {
                let paths: Vec<String> = paths
                    .split(',')
                    .map(|p| lit(&p.replace("r#", "")))
                    .collect();
                format!(
                    "crate::php::load_order({}, &[{}])",
                    json(value),
                    paths.join(", ")
                )
            }
            _ => unreachable!("load_order takes JSON and the paths"),
        },
        // PHP evaluates the right side of `??` only when the left is null.
        AppE::Php {
            op: op @ ("json_or" | "or_else"),
            args,
        } if args.len() == 2 && !crate::body::lazy::costless(&args[1]) => {
            let missing = if *op == "json_or" {
                "is_null"
            } else {
                "is_none"
            };
            format!(
                "{{ let cognate_left = {}; if cognate_left.{missing}() {{ {} }} else {{ cognate_left }} }}",
                top(&args[0]),
                top(&args[1])
            )
        }
        AppE::Php { op, args } => {
            let a: Vec<String> = args.iter().map(expr).collect();
            let q = if FALLIBLE.contains(op) { "?" } else { "" };
            format!("crate::php::{op}({}){q}", a.join(", "))
        }
        AppE::Related {
            of,
            of_optional,
            target,
            kind,
            fk,
            fk_nullable,
            other,
            soft,
        } => {
            let kept = if *soft {
                format!(".filter({target}::deleted_at.is_null())")
            } else {
                String::new()
            };
            let body = |o: &str| match kind {
                RelationKind::BelongsTo => {
                    if *fk_nullable {
                        format!(
                            "match {o}.{fk} {{ Some(key) => {target}::query().filter({target}::{other}.eq(key)){kept}.first().await?, None => None }}"
                        )
                    } else {
                        format!(
                            "{target}::query().filter({target}::{other}.eq({o}.{fk})){kept}.first().await?"
                        )
                    }
                }
                _ => format!(
                    "{target}::query().filter({target}::{fk}.eq({o}.{other})){kept}.first().await?"
                ),
            };
            if *of_optional {
                format!(
                    "match {} {{ Some(cognate_of) => {}, None => None }}",
                    expr(of),
                    body("cognate_of")
                )
            } else {
                format!(
                    "{{ let cognate_of = {}; {} }}",
                    expr(of),
                    body("cognate_of")
                )
            }
        }
        AppE::OptField {
            of,
            field,
            nullable,
            widen,
            time,
            json,
        } => {
            let mut s = format!("{}.map(|m| m.{field})", expr(of));
            if *nullable {
                s.push_str(".flatten()");
            }
            if *widen {
                s.push_str(".map(i64::from)");
            }
            if *time {
                s = format!("crate::clock::at({s})");
            }
            if *json {
                s = format!("crate::php::json_of({s})");
            }
            s
        }
        AppE::MustField {
            of,
            field,
            widen,
            copy: _,
            nullable,
            time,
            json,
        } => {
            let read = format!("crate::php::must({}, {})?.{field}", expr(of), lit(field));
            let read = if *time {
                format!("crate::clock::at({read})")
            } else if *json {
                format!("crate::php::json_of({read})")
            } else {
                read
            };
            match (*widen, *nullable) {
                (true, true) => format!("{read}.map(i64::from)"),
                (true, false) => format!("i64::from({read})"),
                _ => read,
            }
        }
        AppE::Widen(x, nullable) => {
            if *nullable {
                format!("{}.map(i64::from)", expr(x))
            } else {
                format!("i64::from({})", expr(x))
            }
        }
        AppE::Query(q) => query(q),
        AppE::Loaded {
            of,
            of_optional,
            field,
            many,
            wrap,
        } => {
            let read = |o: &str| {
                if *many {
                    format!("{o}.{field}.to_vec()")
                } else if *wrap {
                    format!("Some((*{o}.{field}).clone())")
                } else {
                    format!("(*{o}.{field}).clone()")
                }
            };
            if *of_optional {
                let body = read("cognate_of");
                let body = if *many { format!("Some({body})") } else { body };
                format!(
                    "match {} {{ Some(cognate_of) => {body}, None => None }}",
                    expr(of)
                )
            } else {
                format!(
                    "{{ let cognate_of = {}; {} }}",
                    expr(of),
                    read("cognate_of")
                )
            }
        }
        AppE::ViewLoad {
            value,
            many,
            paths,
            clauses,
        } => {
            // What the conditions compare with, bound before the closures that use it.
            let mut bound = String::new();
            let mut held = clauses.clone();
            for (n, (_, q)) in held.iter_mut().enumerate() {
                for (i, (_, op, v)) in q.filters.iter_mut().enumerate() {
                    if !matches!(*op, "is_null" | "is_not_null") {
                        let name = format!("cognate_when{n}_{i}");
                        let _ = write!(bound, "let {name} = {}; ", expr(v));
                        *v = E::Var(name, Ty::Json);
                    }
                }
            }
            let list = if *many {
                "use laravel::model::ModelList as _; "
            } else {
                ""
            };
            format!(
                "{{ {list}{bound}let mut cognate_of = {}; cognate_of.load_missing({}).await?; cognate_of }}",
                expr(value),
                eager_tree_with(paths, &held, &[])
            )
        }
        AppE::Create {
            model,
            fields,
            sent,
            ..
        } => {
            // A JSON column's value stays as given on PHP's model; `jsonb` reorders its keys.
            let mut json = Vec::new();
            let mut sent_json = Vec::new();
            let if_sent = |f: &str| sent.iter().find(|(x, _)| x == f).map(|(_, c)| c);
            let parts: Vec<String> = fields
                .iter()
                .filter(|(f, _)| if_sent(f).is_none())
                .map(|(f, v)| {
                    if keeps_order(v) {
                        json.push((f, top(v)));
                        format!("{f}: cognate_j{}.clone()", json.len() - 1)
                    } else {
                        format!("{f}: {}", top(v))
                    }
                })
                .collect();
            let create = if sent.is_empty() {
                format!(
                    "laravel::model::create!({model} {{ {}, .. }}).await?",
                    parts.join(", ")
                )
            } else {
                // A key the request left out isn't written: the column takes its default.
                let list: String = parts.iter().map(|p| format!("{p}, ")).collect();
                let mut create = format!(
                    "{{ let mut cognate_new = laravel::model::create!({model} {{ {list}.. }}); "
                );
                for (f, v) in fields {
                    let Some(c) = if_sent(f) else { continue };
                    if keeps_order(v) {
                        let i = json.len() + sent_json.len();
                        let _ = write!(
                            create,
                            "if {} {{ let cognate_value = {}; cognate_new = cognate_new.{f}(cognate_value.clone()); cognate_j{i} = Some(cognate_value); }} ",
                            top(c),
                            top(v)
                        );
                        sent_json.push((i, f));
                        continue;
                    }
                    let _ = write!(
                        create,
                        "if {} {{ cognate_new = cognate_new.{f}({}); }} ",
                        top(c),
                        top(v)
                    );
                }
                create.push_str("cognate_new.await? }");
                create
            };
            if json.is_empty() && sent_json.is_empty() {
                return create;
            }
            let mut lets: String = json
                .iter()
                .enumerate()
                .map(|(i, (_, v))| format!("let cognate_j{i} = {v}; "))
                .collect();
            let mut sets: String = json
                .iter()
                .enumerate()
                .map(|(i, (f, _))| format!("cognate_row.{f} = cognate_j{i}; "))
                .collect();
            for (i, f) in &sent_json {
                let _ = write!(lets, "let mut cognate_j{i} = None; ");
                let _ = write!(
                    sets,
                    "if let Some(cognate_value) = cognate_j{i} {{ cognate_row.{f} = cognate_value; }} "
                );
            }
            format!("{{ {lets}let mut cognate_row = {create}; {sets}cognate_row }}")
        }
        AppE::Held {
            of,
            columns,
            left,
            when,
            sent,
            moved,
        } => {
            let list = |l: &[String]| {
                let l: Vec<String> = l.iter().map(|c| lit(c)).collect();
                format!("&[{}]", l.join(", "))
            };
            let held = |m: &str| {
                format!(
                    "crate::php::json_held(&{m}, {}, {})?",
                    list(columns),
                    list(left)
                )
            };
            let held = |m: &str| {
                let mut row = held(m);
                for (c, after, e) in moved {
                    row = format!(
                        "crate::php::json_moved({row}, {}, {}, {})",
                        lit(c),
                        list(after),
                        top(e)
                    );
                }
                if sent.is_empty() {
                    return row;
                }
                let sent: Vec<String> = sent
                    .iter()
                    .map(|(c, e)| format!("({}, {})", lit(c), top(e)))
                    .collect();
                format!("crate::php::json_sent({}, &[{}])", row, sent.join(", "))
            };
            match (&**of, when) {
                (E::App(a), None) if matches!(&**a, AppE::Upsert(_)) => format!(
                    "{{ let (cognate_row, cognate_made) = {}; if cognate_made {{ {} }} else {{ crate::php::json_finite(&cognate_row)? }} }}",
                    expr(of),
                    held("cognate_row")
                ),
                (_, Some(w)) => format!(
                    "(if {} {{ {} }} else {{ crate::php::json_finite(&{})? }})",
                    expr(w),
                    held(&expr(of)),
                    expr(of)
                ),
                _ => held(&format!("({})", expr(of))),
            }
        }
        AppE::Upsert(u) => super::upsert::upsert(u),
        AppE::Column { value, col } => column(value, col),
        // `&mut` for an owned model and for a `&mut` parameter alike.
        AppE::RefMut { var, model } => format!(
            "std::borrow::BorrowMut::<{model}>::borrow_mut(&mut {})",
            names::ident(var)
        ),
        AppE::MapModels { list, var, body } => format!(
            "{{ let mut cognate_out = Vec::new(); for {} in {} {{ cognate_out.push({}); }} serde_json::Value::Array(cognate_out) }}",
            names::ident(var),
            expr(list),
            json(body)
        ),
        // fresh() reads from this model's writer without pinning later reads.
        AppE::Fresh { of, .. } => match of.as_ref() {
            E::Var(v, _) => format!("{}.fresh().await?", names::ident(v)),
            _ => format!("({}).fresh().await?", expr(of)),
        },
        AppE::PreferredLanguage(list) => {
            format!("crate::php::preferred_language(&request, {})", expr(list))
        }
        AppE::OptChain { of, body } => format!(
            "match {} {{ Some(cognate_of) => Some({}), None => None }}",
            expr(of),
            expr(body)
        ),
        AppE::OptThen { of, body } => format!(
            "match {} {{ Some(cognate_of) => {}, None => None }}",
            expr(of),
            expr(body)
        ),
        AppE::Clock { op, args } => match (*op, args.as_slice()) {
            ("format", [at, E::Str(f)]) => {
                format!("crate::clock::php_format({}, {})", expr(at), lit(f))
            }
            (op, args) => {
                // Carbon's arithmetic (v0.12, `body_carbon.rs`) fails on a date jiff can't hold.
                let q = if matches!(
                    op,
                    "add_months"
                        | "sub_months"
                        | "add_days"
                        | "sub_days"
                        | "diff_in_months"
                        | "diff_in_days"
                ) {
                    "?"
                } else {
                    ""
                };
                let a: Vec<String> = args.iter().map(|x| bare(&expr(x)).to_owned()).collect();
                format!("crate::clock::{op}({}){q}", a.join(", "))
            }
        },
    }
}

/// A collection method (`body_coll.rs`): loops over `(key, model)` pairs, PHP's array rules on
/// array values (`crate::php::coll_*`).
fn model_coll(op: &crate::body::coll::CollOp) -> String {
    use crate::body::coll::CollOp;
    // The `(key, model)` pairs of a list or of keyed models, cloned (the source may be read again).
    let pairs = |list: &E, keyed: bool| -> String {
        if keyed {
            format!("(&{}).iter().cloned()", expr(list))
        } else {
            format!(
                "(&{}).iter().cloned().enumerate().map(|(cognate_i, cognate_m)| (serde_json::Value::from(cognate_i as i64), cognate_m))",
                expr(list)
            )
        }
    };
    let key_let = |key_var: &Option<String>| -> String {
        match key_var {
            Some(k) => format!("let {k} = cognate_k.clone(); "),
            None => String::new(),
        }
    };
    match op {
        CollOp::Filter {
            list,
            keyed,
            var,
            key_var,
            cond,
        } => match cond {
            None => format!("{}.collect::<Vec<_>>()", pairs(list, *keyed)),
            Some(c) => format!(
                "{{ let mut cognate_out = Vec::new(); for (cognate_k, {var}) in {} {{ {}if {} {{ cognate_out.push((cognate_k, {var})); }} }} cognate_out }}",
                pairs(list, *keyed),
                key_let(key_var),
                bare(&expr(c))
            ),
        },
        CollOp::Values { list } => format!(
            "(&{}).iter().map(|(_, cognate_m)| cognate_m.clone()).collect::<Vec<_>>()",
            expr(list)
        ),
        CollOp::Map {
            list,
            keyed,
            var,
            key_var,
            body,
        } => format!(
            "{{ let mut cognate_out = Vec::new(); for (cognate_k, {var}) in {} {{ {}cognate_out.push((cognate_k, {})); }} crate::php::keyed_array(cognate_out) }}",
            pairs(list, *keyed),
            key_let(key_var),
            json(body)
        ),
        CollOp::MapBlock {
            list,
            keyed,
            var,
            key_var,
            body,
            ret,
            falls_through,
            value,
        } => {
            // The callback's statements in an async block whose output type is pinned
            // (`crate::php::block`): its `return Ok(..)` ends the block, and a query in it is
            // awaited where PHP runs it.
            let mut b = String::new();
            for st in body {
                stmt(&mut b, st, 0);
            }
            if *falls_through {
                b.push_str("Ok(serde_json::Value::Null)\n");
            }
            let ty = rust_ty(ret);
            format!(
                "{{ let mut cognate_out = Vec::new(); for (cognate_k, {var}) in {} {{ {}let cognate_v: {ty} = crate::php::block::<{ty}, _>(async {{\n{b}}}).await?; cognate_out.push((cognate_k, {})); }} crate::php::keyed_array(cognate_out) }}",
                pairs(list, *keyed),
                key_let(key_var),
                json(value)
            )
        }
        CollOp::KeyBy {
            list,
            keyed,
            var,
            key,
        } => format!(
            "crate::php::php_keyed({{ let mut cognate_out = Vec::new(); for (_, {var}) in {} {{ cognate_out.push(({}, {var})); }} cognate_out }})?",
            pairs(list, *keyed),
            json(key)
        ),
        CollOp::Get { list, key } => {
            format!("crate::php::keyed_get(&{}, {})?", expr(list), json(key))
        }
        CollOp::First { list, keyed } => {
            if *keyed {
                format!(
                    "(&{}).first().map(|(_, cognate_m)| cognate_m.clone())",
                    expr(list)
                )
            } else {
                format!("(&{}).first().cloned()", expr(list))
            }
        }
        CollOp::Take { list, keyed, n } => {
            if *n >= 0 {
                format!("{}.take({n}).collect::<Vec<_>>()", pairs(list, *keyed))
            } else {
                format!(
                    "{{ let cognate_all: Vec<_> = {}.collect(); let cognate_skip = cognate_all.len().saturating_sub({}); cognate_all.into_iter().skip(cognate_skip).collect::<Vec<_>>() }}",
                    pairs(list, *keyed),
                    n.unsigned_abs()
                )
            }
        }
        CollOp::JsonFilter(v) => format!("crate::php::coll_filter(&{})?", json(v)),
        CollOp::JsonTake(v, n) => format!("crate::php::coll_take(&{}, {n})?", json(v)),
        CollOp::JsonValues(v) => format!("crate::php::coll_values(&{})?", json(v)),
        CollOp::JsonCount(v) => format!("crate::php::coll_count(&{})?", json(v)),
        CollOp::FlatMap {
            list,
            keyed,
            var,
            key_var,
            body,
        } => format!(
            "crate::php::coll_collapse({{ let mut cognate_out = Vec::new(); for ({}, {var}) in {} {{ {}cognate_out.push({}); }} cognate_out }})?",
            if key_var.is_some() { "cognate_k" } else { "_" },
            pairs(list, *keyed),
            key_let(key_var),
            json(body)
        ),
        CollOp::JsonMap {
            list,
            var,
            key_var,
            item,
            body,
        } => {
            let conv = match *item {
                "str" => "crate::php::strict_text(cognate_item)?",
                _ => "cognate_item",
            };
            format!(
                "{{ let mut cognate_out = Vec::new(); for (cognate_k, cognate_item) in crate::php::foreach_entries(&{})? {{ let {var} = {conv}; {}cognate_out.push((cognate_k, {})); }} crate::php::keyed_array(cognate_out) }}",
                json(list),
                key_let(key_var),
                json(body)
            )
        }
        CollOp::JsonUnique(v) => format!("crate::php::coll_unique(&{})?", json(v)),
    }
}

/// Eager-load paths as laravel-rust descriptors: steps that share a first relation are one
/// descriptor with its nested loads (`Post::comments.with((Comment::author, Comment::tags))`), several are a
/// tuple.
///
/// `soft`: the paths (from the query's model) whose related model leaves out its soft-deleted
/// rows.
pub(super) fn eager_tree(paths: &[LoadPath], soft: &[(String, String)]) -> String {
    let mut kept: Vec<(LoadPath, AppQuery)> = Vec::new();
    for path in paths {
        let mut at = String::new();
        for (n, (_, f)) in path.iter().enumerate() {
            if n > 0 {
                at.push('.');
            }
            at.push_str(f);
            if let Some((_, target)) = soft.iter().find(|(p, _)| *p == at)
                && !kept.iter().any(|(p, _)| p == &path[..=n])
            {
                let mut q = AppQuery::of(target, "");
                q.hide_deleted();
                kept.push((path[..=n].to_vec(), q));
            }
        }
    }
    eager_tree_with(paths, &kept, &[])
}

/// [`eager_tree`] of the paths after `before`, with the clauses each relation's query has.
fn eager_tree_with(
    paths: &[LoadPath],
    with: &[(LoadPath, AppQuery)],
    before: &[(String, String)],
) -> String {
    let mut firsts: Vec<(String, String)> = Vec::new();
    for p in paths {
        if let Some(head) = p.first()
            && !firsts.contains(head)
        {
            firsts.push(head.clone());
        }
    }
    let parts: Vec<String> = firsts
        .iter()
        .map(|(m, f)| {
            let rest: Vec<Vec<(String, String)>> = paths
                .iter()
                .filter(|p| p.first() == Some(&(m.clone(), f.clone())) && p.len() > 1)
                .map(|p| p[1..].to_vec())
                .collect();
            let mut at = before.to_vec();
            at.push((m.clone(), f.clone()));
            let mut out = format!("{m}::{f}");
            if let Some((_, q)) = with.iter().find(|(p, _)| *p == at) {
                let _ = write!(out, ".query(|cognate_q| cognate_q{})", clauses(q));
            }
            if !rest.is_empty() {
                let _ = write!(out, ".with({})", eager_tree_with(&rest, with, &at));
            }
            out
        })
        .collect();
    if parts.len() == 1 {
        parts[0].clone()
    } else {
        format!("({})", parts.join(", "))
    }
}

/// An expression without the parentheses around the whole of it (a condition of `if` or `while`,
/// where rustc's `unused_parens` lint rejects them).
fn bare(x: &str) -> &str {
    let Some(inner) = x.strip_prefix('(').and_then(|r| r.strip_suffix(')')) else {
        return x;
    };
    let mut depth = 0_i32;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return x;
                }
            }
            _ => {}
        }
    }
    if depth == 0 { inner } else { x }
}

/// PHP's `null` for a nullable column: the column's own null.
fn is_null(v: &E) -> bool {
    matches!(v, E::App(a) if matches!(&**a, AppE::Php { op: "none", .. }))
}

/// A column's own null with its Rust type named: `create!` takes a value of more than one type.
fn null_of(ty: &FieldType) -> Option<String> {
    let name = match ty {
        FieldType::I16 => "i16",
        FieldType::I32 => "i32",
        FieldType::I64 => "i64",
        FieldType::F32 => "f32",
        FieldType::F64 => "f64",
        FieldType::Decimal => "laravel::numeric::Decimal",
        FieldType::Bool => "bool",
        FieldType::Text => "String",
        FieldType::Uuid => "laravel::str::Uuid",
        FieldType::Json => "crate::php::PhpJson",
        FieldType::Timestamp => "crate::clock::DbTime",
        FieldType::Date => "laravel::time::civil::Date",
        FieldType::Time => "laravel::time::civil::Time",
        FieldType::DateTime => "laravel::time::civil::DateTime",
        FieldType::Bytes => "Vec<u8>",
        FieldType::IpAddr => "std::net::IpAddr",
        FieldType::PasswordHash => "laravel::hash::PasswordHash",
        FieldType::RememberToken => "laravel::auth::RememberToken",
        FieldType::Enum(name) => {
            return Some(format!("crate::php::none::<crate::models::{name}>()"));
        }
        FieldType::MorphType(_) => return None,
    };
    Some(format!("crate::php::none::<{name}>()"))
}

/// A value given to a JSON column: PHP's model keeps its keys in the order given.
pub(super) fn keeps_order(v: &E) -> bool {
    matches!(v, E::App(a) if matches!(&**a, AppE::Column { value, col } if col.ty == FieldType::Json && !is_null(value)))
}

/// A value converted into a column's Rust type.
fn column(value: &E, col: &ColTy) -> String {
    let v = expr(value);
    if is_null(value) {
        return null_of(&col.ty).unwrap_or(v);
    }
    let conv = |x: &str| -> String {
        match &col.ty {
            FieldType::F64 => format!("crate::php::db_float_param({})?", bare(x)),
            FieldType::I32 => format!("crate::php::to_i32({x})?"),
            FieldType::I16 => format!("crate::php::to_i16({x})?"),
            FieldType::Text if col.encrypted => format!("crate::php::encrypt({x})?"),
            FieldType::Timestamp | FieldType::DateTime => format!("crate::clock::db_time({x})"),
            FieldType::Uuid => format!("crate::php::to_uuid({x})?"),
            FieldType::Json => format!("crate::php::PhpJson::from({})", bare(x)),
            // PHP's `hashed` cast on set (v0.11): `Hash::make()` unless it is a hash already.
            FieldType::PasswordHash => format!("crate::php::hashed_cast(&{x}).await?"),
            _ => x.to_owned(),
        }
    };
    if col.from_opt && col.ty == FieldType::F64 {
        return format!("({v}).map(crate::php::db_float_param).transpose()?");
    }
    if col.from_opt && col.ty == FieldType::PasswordHash {
        return format!(
            "match {v} {{ Some(cognate_text) => Some(crate::php::hashed_cast(&cognate_text).await?), None => None }}"
        );
    }
    let needs_conv = matches!(
        col.ty,
        FieldType::I32 | FieldType::I16 | FieldType::Uuid | FieldType::PasswordHash
    ) || (col.encrypted && col.ty == FieldType::Text);
    if col.from_opt && matches!(col.ty, FieldType::Timestamp | FieldType::DateTime) {
        return format!("{v}.map(crate::clock::db_time)");
    }
    if col.from_opt && col.ty == FieldType::Json {
        return format!("{v}.and_then(crate::php::opt_php_json)");
    }
    if col.from_opt {
        if needs_conv {
            let inner = conv("v");
            let inner = inner.trim_end_matches('?').to_owned();
            return format!("{v}.map(|v| {inner}).transpose()?");
        }
        return v;
    }
    // An `array` cast leaves null alone: the column's own null.
    if col.nullable && col.ty == FieldType::Json {
        return format!("crate::php::opt_php_json({})", bare(&v));
    }
    let c = conv(&v);
    if col.nullable {
        format!("Some({c})")
    } else {
        c
    }
}

/// One clause of a query, its value as Rust code (not read by one that takes none).
fn clause(m: &str, f: &str, op: &str, value: &str) -> String {
    match op {
        "is_null" | "is_not_null" => format!("{m}::{f}.{op}()"),
        "eq_raw" => format!("{m}::{f}.eq({value})"),
        "like" => format!("crate::php::like({m}::{f}.expr(), {value})"),
        op => format!("{m}::{f}.{op}({value})"),
    }
}

/// A clause of `when()`: its values are worked out only when the test holds, then given to the
/// builder's own `when_some`.
fn conditional(m: &str, when: &When) -> String {
    let takes = |op: &str| !matches!(op, "is_null" | "is_not_null");
    let values: Vec<String> = when
        .any
        .iter()
        .filter(|(_, op, _)| takes(op))
        .map(|(_, _, v)| top(v))
        .collect();
    let names: Vec<String> = match values.len() {
        1 => vec!["value".to_owned()],
        n => (1..=n).map(|i| format!("value{i}")).collect(),
    };
    let mut name = names.iter();
    let clauses: Vec<String> = when
        .any
        .iter()
        .map(|(f, op, _)| {
            let value = if takes(op) { name.next() } else { None };
            clause(m, f, op, value.map_or("", String::as_str))
        })
        .collect();
    let clauses = clauses.join(" | ");
    let mut test = if when.guards.is_empty() {
        top(&when.test)
    } else {
        expr(&when.test)
    };
    for (binding, value, _) in &when.guards {
        let _ = write!(test, " && let Some({binding}) = {}", expr(value));
    }
    let tuple = |list: &[String]| match list {
        [one] => one.clone(),
        list => format!("({})", list.join(", ")),
    };
    if values.is_empty() {
        return format!(".when({test}, |query| query.filter({clauses}))");
    }
    format!(
        ".when_some(if {test} {{ Some({}) }} else {{ None }}, |query, {}| query.filter({clauses}))",
        tuple(&values),
        tuple(&names)
    )
}

/// A column of a row in the JSON PHP shows for it.
fn leaf(field: &str, dated: bool) -> String {
    if dated {
        format!("crate::php::date_cast_value(row.{field})?")
    } else {
        format!("crate::php::json_leaf(&row.{field})?")
    }
}

/// A query's conditions and order, as calls on its builder.
fn clauses(q: &AppQuery) -> String {
    let m = &q.model;
    let mut s = String::new();
    for (f, op, v) in &q.filters {
        match *op {
            "is_null" | "is_not_null" => {
                let _ = write!(s, ".filter({m}::{f}.{op}())");
            }
            "is_in_text" | "is_not_in_text" => {
                let method = if *op == "is_in_text" {
                    "is_in"
                } else {
                    "is_not_in"
                };
                // Through the column's expression: PHP binds a null in the list as NULL, which
                // the typed `is_in` of a NOT NULL column can't take (also below).
                let _ = write!(
                    s,
                    ".filter({m}::{f}.expr().{method}(crate::php::text_list({})?))",
                    expr(v)
                );
            }
            "is_in_i64" | "is_not_in_i64" | "is_in_i32" | "is_not_in_i32" | "is_in_i16"
            | "is_not_in_i16" => {
                let method = if op.starts_with("is_in") {
                    "is_in"
                } else {
                    "is_not_in"
                };
                let bits = &op[op.len() - 2..];
                let list = format!("crate::php::int_list({}, {bits})?", expr(v));
                let _ = write!(s, ".filter({m}::{f}.expr().{method}({list}))");
            }
            "eq_raw" => {
                let _ = write!(s, ".filter({m}::{f}.eq({}))", top(v));
                // A relation's query also asks for a foreign key that isn't null, so a null key
                // finds no row.
                if matches!(v, E::App(a) if matches!(&**a, AppE::Column { col, .. } if col.from_opt))
                {
                    let _ = write!(s, ".filter({m}::{f}.is_not_null())");
                }
            }
            "like" => {
                let _ = write!(s, ".filter({})", clause(m, f, op, &top(v)));
            }
            op => {
                let _ = write!(s, ".filter({m}::{f}.{op}({}))", top(v));
            }
        }
    }
    for group in &q.groups {
        let clauses: Vec<String> = group
            .iter()
            .map(|(f, op, v)| clause(m, f, op, &top(v)))
            .collect();
        let _ = write!(s, ".filter({})", clauses.join(" | "));
    }
    for (f, desc) in &q.order {
        if *desc {
            let _ = write!(s, ".order_by({m}::{f}.desc())");
        } else {
            let _ = write!(s, ".order_by({m}::{f})");
        }
    }
    s
}

/// A query, run.
fn query(q: &AppQuery) -> String {
    query_counted(q, true)
}

/// A query, run. `counted`: something reads how many rows its `update()` or `delete()` wrote.
fn query_counted(q: &AppQuery, counted: bool) -> String {
    let rows = |write: String| {
        if counted {
            format!("crate::php::affected({write}).await?")
        } else {
            format!("i64::try_from({write}.await?).unwrap_or(i64::MAX)")
        }
    };
    let m = &q.model;
    let mut s = format!("{m}::query()");
    s.push_str(&clauses(q));
    for when in &q.whens {
        s.push_str(&conditional(m, when));
    }
    if let Some(n) = q.limit {
        let _ = write!(s, ".limit({n})");
    }
    if let Some(lock) = q.lock {
        s.push_str(lock);
    }
    // v0.11: `with('a.b')` as laravel-rust's eager loads (one `where fk in (..)` query per
    // relation, as Eloquent runs them).
    if !q.with_rust.is_empty()
        && matches!(
            q.end,
            QEnd::Get | QEnd::Page(..) | QEnd::First | QEnd::FirstOrFail | QEnd::Find(..)
        )
    {
        let _ = write!(
            s,
            ".with({})",
            eager_tree(&q.with_rust, q.soft_with.as_deref().unwrap_or_default())
        );
    }
    if q.end.gives_models() {
        for (field, soft) in &q.counts {
            let relation = format!("{}::{field}", q.model);
            let _ = match soft {
                Some(target) => write!(
                    s,
                    ".with_count_where({relation}, {target}::deleted_at.is_null())"
                ),
                None => write!(s, ".with_count({relation})"),
            };
        }
    }
    let run = match &q.end {
        QEnd::Get => format!("{s}.get().await?"),
        QEnd::Page(state, simple) => {
            let state = match &**state {
                E::Var(name, _) => name.clone(),
                other => expr(other),
            };
            let rows = format!(
                "{s}.offset(crate::http::page::offset(&{state})).limit(crate::http::page::limit(&{state})).get().await?"
            );
            if *simple {
                format!("crate::http::page::simple({rows}, &mut {state})")
            } else {
                rows
            }
        }
        QEnd::First => format!("{s}.first().await?"),
        QEnd::FirstOrFail => found_or_missing(&format!("{s}.first().await?"), &q.class, false),
        // PHP's int from the row count, as a call: it needs no parentheses wherever it stands (a
        // guard's match arm, an argument), which rustc's `unused_parens` would flag.
        QEnd::Count => format!("i64::try_from({s}.count().await?).unwrap_or(i64::MAX)"),
        QEnd::Exists => format!("{s}.exists().await?"),
        QEnd::Find(k, fail) => {
            let first = format!("{s}.filter({m}::id.eq({})).first().await?", top(k));
            if *fail {
                found_or_missing(&first, &q.class, q.find_key.is_some())
            } else {
                first
            }
        }
        // The entire plucked list becomes JSON here, including any nullable floats.
        QEnd::Pluck(f) => {
            format!("serde_json::json!(crate::php::json_leaf({s}.pluck({m}::{f}).await?)?)")
        }
        QEnd::PluckCast(f, "decrypt") => {
            format!("serde_json::json!(crate::php::decrypt_each({s}.pluck({m}::{f}).await?)?)")
        }
        QEnd::PluckCast(f, "date") => {
            format!(
                "serde_json::Value::Array({s}.pluck({m}::{f}).await?.into_iter().map(crate::php::date_cast_value).collect::<laravel::Result<Vec<_>>>()?)"
            )
        }
        QEnd::PluckCast(f, _) => {
            format!("serde_json::json!(crate::php::hash_texts({s}.pluck({m}::{f}).await?))")
        }
        // Laravel's `Builder::delete()` / `update()`: one statement, no model events (v0.11).
        QEnd::Delete => rows(format!("{s}.delete()")),
        QEnd::PluckList(f) => format!("{s}.pluck({m}::{f}).await?"),
        QEnd::MySqlUpsert(write) => {
            let mut rows = Vec::new();
            for (id, text) in &write.rows {
                let mut row = format!("laravel::db::Values::new().set(\"id\", {id}_i64)");
                for (key, value) in text {
                    let _ = write!(row, ".set({}, {}.to_owned())", lit(key), lit(value));
                }
                rows.push(row);
            }
            let rows = rows.join(", ");
            format!(
                "i64::try_from(laravel::db::table({}).upsert(vec![{rows}], [\"id\"], [{}]).await?).unwrap_or(i64::MAX)",
                lit(&write.table),
                lit(&write.update)
            )
        }
        QEnd::Update(sets) => {
            let mut values = "laravel::db::Values::new()".to_owned();
            for (f, v) in sets {
                let _ = write!(values, ".set({m}::{f}.name(), {})", top(v));
            }
            rows(format!("{s}.update_values({values})"))
        }
        QEnd::GetFields(fields, true) => {
            let columns: Vec<String> = fields.iter().map(|(f, ..)| format!("{m}::{f}")).collect();
            let parts: Vec<String> = fields
                .iter()
                .enumerate()
                .map(|(i, (_, c, dated))| format!("{}: ({})", lit(c), leaf(&i.to_string(), *dated)))
                .collect();
            format!(
                "serde_json::Value::Array(crate::php::columns({s}.select_column({}), ({},)).await?.into_iter().map(|row| Ok(serde_json::json!({{ {} }}))).collect::<laravel::Result<Vec<_>>>()?)",
                columns[0],
                columns.join(", "),
                parts.join(", ")
            )
        }
        QEnd::GetFields(fields, false) => {
            // Check just the selected columns before serde_json can replace a float with null.
            // Outside a request, propagate the first failure out of the iterator.
            let parts: Vec<String> = fields
                .iter()
                .map(|(f, c, dated)| format!("{}: ({})", lit(c), leaf(f, *dated)))
                .collect();
            format!(
                "serde_json::Value::Array({s}.get().await?.into_iter().map(|row| Ok(serde_json::json!({{ {} }}))).collect::<laravel::Result<Vec<_>>>()?)",
                parts.join(", ")
            )
        }
    };
    // Optional values compared with NOT NULL columns: no row matches null.
    let mut run = run;
    for (binding, value, _) in q.guards.iter().rev() {
        let empty = match &q.end {
            QEnd::Get | QEnd::Page(..) => "Vec::new()".to_owned(),
            QEnd::First | QEnd::Find(_, false) => "None".to_owned(),
            QEnd::Count => "0_i64".to_owned(),
            QEnd::Exists => "false".to_owned(),
            QEnd::Pluck(_) | QEnd::PluckCast(..) | QEnd::GetFields(..) => {
                "serde_json::json!([])".to_owned()
            }
            QEnd::Delete | QEnd::Update(_) | QEnd::MySqlUpsert(_) => "0_i64".to_owned(),
            QEnd::PluckList(_) => "Vec::new()".to_owned(),
            // PHP's `findOrFail(null)`, or `where($col, null)->firstOrFail()`: no row, its
            // `ModelNotFoundException` without a key.
            QEnd::FirstOrFail | QEnd::Find(_, true) => {
                format!("return Err({})", missing(&q.class, q.find_key.is_some()))
            }
        };
        run = format!(
            "match {} {{ Some({binding}) => {run}, None => {empty} }}",
            expr(value)
        );
    }
    let run = match &q.connection {
        None => run,
        Some(c) => {
            let conn = super::connection(c);
            format!(
                "laravel::db::using_connection({conn}, async {{ Ok::<_, laravel::Error>({run}) }}).await?"
            )
        }
    };
    // `findOrFail($key)`: the key as the app gave it, evaluated once, and the ids
    // `ModelNotFoundException::setModel` prints for it.
    match &q.find_key {
        Some((key, _)) => format!(
            "{{ let {FIND_KEY} = {}; let cognate_find_ids = crate::php::model_ids(&{FIND_KEY}); {run} }}",
            top(key)
        ),
        None => run,
    }
}

/// A query's `firstOrFail()` or `findOrFail()` (`first`, the query's `first()`): the model, or
/// Eloquent's `ModelNotFoundException` for `class` (Laravel's `Builder::firstOrFail` and
/// `findOrFail`), as PHP raises it: a catch sees it with PHP's message, and uncaught it is
/// Laravel's 404 with that message.
fn found_or_missing(first: &str, class: &str, keyed: bool) -> String {
    format!(
        "match {first} {{ Some(cognate_found) => cognate_found, None => return Err({}) }}",
        missing(class, keyed)
    )
}

/// `ModelNotFoundException` for `class`: with `findOrFail()`'s ids (`cognate_find_ids`, bound with
/// the key) or, for `firstOrFail()`, none.
fn missing(class: &str, keyed: bool) -> String {
    let ids = if keyed {
        "cognate_find_ids"
    } else {
        "Vec::new()"
    };
    format!(
        "crate::errors::Exception::model_not_found({}, {ids})",
        lit(class)
    )
}

#[allow(dead_code)]
fn _unused(f: &AppFn) -> String {
    call(f)
}

/// `crate::errors::Exception::app(..)` of one of the app's exceptions with literal arguments.
fn exception_new(new: &crate::exceptions::ExcNew) -> String {
    let value = |v: &crate::exceptions::ExcLit| match v {
        crate::exceptions::ExcLit::Str(s) => format!("{}.to_owned()", lit(s)),
        crate::exceptions::ExcLit::Int(n) => format!("{n}_i64"),
    };
    let classes: Vec<String> = new.classes.iter().map(|c| lit(c)).collect();
    let props: Vec<String> = new
        .props
        .iter()
        .map(|(p, v)| format!("({}, serde_json::Value::from({}))", lit(p), value(v)))
        .collect();
    format!(
        "crate::errors::Exception::app(&[{}], {}, vec![{}])",
        classes.join(", "),
        new.message
            .as_ref()
            .map_or_else(|| "String::new()".to_owned(), value),
        props.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packets(end: QEnd, guards: Vec<(String, E, Ty)>, find_key: Option<(E, Ty)>) -> AppQuery {
        AppQuery {
            model: "Packet".to_owned(),
            class: "App\\Models\\Packet".to_owned(),
            connection: None,
            filters: Vec::new(),
            groups: Vec::new(),
            whens: Vec::new(),
            order: Vec::new(),
            limit: None,
            lock: None,
            with: Vec::new(),
            with_rust: Vec::new(),
            end,
            guards,
            find_key,
            soft: true,
            soft_with: None,
            counts: Vec::new(),
        }
    }

    #[test]
    fn query_json_checks_float_leaves_before_materializing_them() {
        let pluck = query(&packets(QEnd::Pluck("weight".into()), vec![], None));
        assert_eq!(
            pluck,
            "serde_json::json!(crate::php::json_leaf(Packet::query().pluck(Packet::weight).await?)?)"
        );
        let fields = query(&packets(
            QEnd::GetFields(
                vec![
                    ("weight".into(), "weight".into(), false),
                    ("cost".into(), "cost".into(), false),
                ],
                false,
            ),
            vec![],
            None,
        ));
        for name in ["weight", "cost"] {
            assert!(
                fields.contains(&format!("crate::php::json_leaf(&row.{name})?")),
                "{fields}"
            );
        }
        assert_eq!(fields.matches("json_leaf(").count(), 2, "{fields}");
        assert!(
            fields.contains(".collect::<laravel::Result<Vec<_>>>()?"),
            "{fields}"
        );
        // Iterating the native values is not a JSON conversion.
        let list = query(&packets(QEnd::PluckList("weight".into()), vec![], None));
        assert_eq!(list, "Packet::query().pluck(Packet::weight).await?");
    }

    #[test]
    fn a_float_parameter_is_bound_once_and_keeps_null() {
        let mut col = ColTy {
            ty: FieldType::F64,
            nullable: false,
            from_opt: false,
            encrypted: false,
        };
        let value = E::Var("rate".into(), Ty::Float);
        assert_eq!(column(&value, &col), "crate::php::db_float_param(rate)?");
        let sum = E::Binary(
            crate::php::BinOp::Add,
            Box::new(value.clone()),
            Box::new(E::Float(0.1)),
            Ty::Float,
        );
        assert_eq!(
            column(&sum, &col),
            "crate::php::db_float_param(rate + 0.1_f64)?"
        );
        col.nullable = true;
        assert_eq!(
            column(&value, &col),
            "Some(crate::php::db_float_param(rate)?)"
        );
        col.from_opt = true;
        let optional = E::Var("rate".into(), Ty::Opt(Box::new(Ty::Float)));
        assert_eq!(
            column(&optional, &col),
            "(rate.clone()).map(crate::php::db_float_param).transpose()?"
        );
    }

    fn id_column(value: E, from_opt: bool) -> E {
        E::App(Box::new(AppE::Column {
            value: Box::new(value),
            col: ColTy {
                ty: FieldType::I64,
                nullable: false,
                from_opt,
                encrypted: false,
            },
        }))
    }

    /// The rows of a mass delete are counted only where something reads their number.
    #[test]
    fn a_mass_delete_counts_its_rows_when_they_are_read() {
        let write = E::App(Box::new(AppE::Query(Box::new(packets(
            QEnd::Delete,
            Vec::new(),
            None,
        )))));
        assert_eq!(
            top(&write),
            "crate::php::affected(Packet::query().delete()).await?"
        );
        assert_eq!(
            effect(&write),
            "i64::try_from(Packet::query().delete().await?).unwrap_or(i64::MAX)"
        );
    }

    const MISSING: &str =
        "return Err(crate::errors::Exception::model_not_found(\"App\\\\Models\\\\Packet\", ";

    /// `findOrFail($id)` with route text: the key is bound once as the app gave it, and its ids
    /// computed, before the query takes it as an integer; no row is PHP's
    /// `ModelNotFoundException` with those ids ("09" stays "09").
    #[test]
    fn find_or_fail_prints_the_key_as_the_app_gave_it() {
        let key = id_column(
            E::App(Box::new(AppE::Php {
                op: "text_int_key",
                args: vec![E::Var(FIND_KEY.to_owned(), Ty::Str)],
            })),
            false,
        );
        let q = packets(
            QEnd::Find(key, true),
            Vec::new(),
            Some((E::Var("id".to_owned(), Ty::Str), Ty::Str)),
        );
        let code = query(&q);
        assert!(
            code.starts_with("{ let cognate_find_key = id.clone(); let cognate_find_ids = crate::php::model_ids(&cognate_find_key); match Packet::query().filter(Packet::id.eq(crate::php::text_int_key(cognate_find_key.clone())?)).first().await? { Some(cognate_found) => cognate_found, None => "),
            "{code}"
        );
        assert!(
            code.ends_with(&format!("{MISSING}cognate_find_ids)) }} }}")),
            "{code}"
        );
        assert!(!code.contains("first_or_fail"), "{code}");
    }

    /// `findOrFail($key)` of an optional key: null is PHP's `findOrFail(null)`, the same
    /// `ModelNotFoundException`, without ids (`model_ids` of `None`), which a catch of
    /// `ModelNotFoundException` takes; before, it was an `HttpException` with no message.
    #[test]
    fn find_or_fail_of_null_is_model_not_found_without_a_key() {
        let key = id_column(E::Var("cognate_key0".to_owned(), Ty::Int), false);
        let guard = (
            "cognate_key0".to_owned(),
            E::Var(FIND_KEY.to_owned(), Ty::Opt(Box::new(Ty::Int))),
            Ty::Int,
        );
        let q = packets(
            QEnd::Find(key, true),
            vec![guard],
            Some((
                E::Var("id".to_owned(), Ty::Opt(Box::new(Ty::Int))),
                Ty::Opt(Box::new(Ty::Int)),
            )),
        );
        let code = query(&q);
        assert!(
            code.contains(&format!(
                "None => {MISSING}cognate_find_ids)) }}, None => {MISSING}cognate_find_ids)) }} }}"
            )),
            "{code}"
        );
        assert!(!code.contains("Exception::http(404"), "{code}");
    }

    /// `count()` behind a guard (a nullable value compared with a NOT NULL column): the match arm
    /// holds a call, not a parenthesized cast, which `unused_parens` flags there and fails a
    /// build with warnings denied.
    #[test]
    fn a_guarded_count_has_no_parentheses_in_its_match_arm() {
        let mut q = packets(QEnd::Count, Vec::new(), None);
        q.filters.push((
            "id".to_owned(),
            "eq",
            id_column(E::Var("cognate_key0".to_owned(), Ty::Int), false),
        ));
        q.guards.push((
            "cognate_key0".to_owned(),
            E::Var("parent_id".to_owned(), Ty::Opt(Box::new(Ty::Int))),
            Ty::Int,
        ));
        assert_eq!(
            query(&q),
            "match parent_id.clone() { Some(cognate_key0) => i64::try_from(Packet::query().filter(Packet::id.eq(cognate_key0)).count().await?).unwrap_or(i64::MAX), None => 0_i64 }"
        );
    }

    #[test]
    fn fresh_uses_the_models_writer_and_keeps_a_missing_row_optional() {
        let fresh = AppE::Fresh {
            model: "Packet".to_owned(),
            of: Box::new(E::Var("packet".to_owned(), Ty::Model("Packet".to_owned()))),
        };
        assert_eq!(app_expr(&fresh), "packet.fresh().await?");
        let first = packets(QEnd::First, Vec::new(), None);
        assert_eq!(query(&first), "Packet::query().first().await?");
    }
    /// `firstOrFail()`, also when a filter's value is null (no row matches it), and `refresh()`:
    /// `ModelNotFoundException` without ids.
    #[test]
    fn first_or_fail_and_refresh_are_model_not_found_without_a_key() {
        let mut q = packets(QEnd::FirstOrFail, Vec::new(), None);
        assert_eq!(
            query(&q),
            format!(
                "match Packet::query().first().await? {{ Some(cognate_found) => cognate_found, None => {MISSING}Vec::new())) }}"
            )
        );
        q.guards.push((
            "cognate_key0".to_owned(),
            E::Var("code".to_owned(), Ty::Opt(Box::new(Ty::Str))),
            Ty::Str,
        ));
        assert!(
            query(&q).ends_with(&format!("None => {MISSING}Vec::new())) }}")),
            "{}",
            query(&q)
        );
        let mut s = String::new();
        app_stmt(
            &mut s,
            &AppS::Refresh {
                var: "packet".to_owned(),
                model: "Packet".to_owned(),
                class: "App\\Models\\Packet".to_owned(),
            },
            0,
        );
        assert_eq!(
            s.trim(),
            "crate::models::cognate_refresh_packet(&mut packet).await?;"
        );
    }
}
