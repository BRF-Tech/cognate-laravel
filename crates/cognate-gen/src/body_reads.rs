//! Reads of validated input that run after the body may have written something. Such a read answers
//! 501 for a value of another PHP type than the one the code was generated for
//! ([`InputRead::Exact`], [`InputRead::Column`]), which would leave the rows written before it: so
//! its type is checked right after the validation, before anything is written. A conversion that
//! has a 501 of its own ([`conversion`]) runs once before the first write too, for that 501 alone:
//! what else it raises is PHP's, at PHP's place.

use std::collections::{BTreeMap, BTreeSet};

use super::app::{AppE, AppS};
use super::walk::{Visit, each_call_in_stmts};
use super::{E, InputRead, S, Ty, WRITE_METHODS, php_write_count};
use crate::inputs::is_request;
use crate::late::{Part, Proof, Step};
use crate::php::{self, Expr, Stmt};
use crate::service_stops::Island;

/// Where a body may write first.
#[derive(Debug, Clone, Copy)]
pub(super) struct AfterWrite {
    /// The first statement that may write.
    pub write: usize,
    /// The first one whose reads may follow a write.
    pub reads: usize,
}

/// [`AfterWrite`] of a body whose statements up to `at` are translated, if `source` (translated as
/// `out`, from `at` on) may write. A call of one of the app's functions or services counts as a
/// write, and `package` says a package was called. The values a single write takes are read before
/// it.
pub(super) fn after_write(
    source: &[Stmt],
    out: &[S],
    at: usize,
    injected: &BTreeMap<String, String>,
    package: bool,
) -> Option<AfterWrite> {
    let mut writes = usize::from(package);
    writes += source
        .iter()
        .map(|s| php_write_count(s, injected))
        .sum::<usize>();
    each_call_in_stmts(out, &mut |v| {
        if let Visit::Call { .. } | Visit::Service(_) = v {
            writes += 1;
        }
    });
    let one = matches!(source, [Stmt::Expr(..) | Stmt::Return(..)]);
    let reads = match writes {
        0 => return None,
        1 if one => at + out.len(),
        _ => at,
    };
    Some(AfterWrite { write: at, reads })
}

/// A PHP statement of a body, and where its translation starts.
#[derive(Debug, Clone, Copy)]
pub(super) struct Mark {
    pub at: usize,
    line: u32,
    writes: bool,
    first: bool,
    flows: bool,
}

/// The [`Mark`] of `source`, translated from `at` on. `package`: it called a package.
pub(super) fn mark(
    source: &Stmt,
    at: usize,
    injected: &BTreeMap<String, String>,
    package: bool,
) -> Mark {
    let writes = php_write_count(source, injected) + usize::from(package);
    let one = matches!(source, Stmt::Expr(..) | Stmt::Return(..));
    Mark {
        at,
        line: source.line(),
        writes: writes > 0,
        first: writes > 0 && !(one && writes == 1),
        flows: flows(source),
    }
}

/// Whether what `s` wrote is there for the next statement: not after an `if` whose every branch
/// leaves the body, unless a condition may have written it.
fn flows(s: &Stmt) -> bool {
    let Stmt::If {
        branches,
        otherwise,
        ..
    } = s
    else {
        return true;
    };
    let mut asks = false;
    for (cond, _) in branches {
        php::visit_expr(cond, &mut |e| {
            asks |= match e {
                Expr::MethodCall { object, method, .. } => {
                    !is_request(object) || writes_named(method)
                }
                Expr::StaticCall { .. } => true,
                _ => false,
            };
        });
    }
    asks || !branches
        .iter()
        .map(|(_, b)| b)
        .chain(otherwise)
        .all(|b| ends(b))
}

/// Whether a block always ends its body.
fn ends(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(..) | Stmt::Expr(_, Expr::Throw(_))) => true,
        Some(Stmt::Expr(_, Expr::Call(name, _))) => name == "abort",
        _ => false,
    }
}

fn writes_named(method: &str) -> bool {
    WRITE_METHODS.contains(&method.to_ascii_lowercase().as_str())
}

/// The first `$request->validate()` of a body that runs after a write: its statement and line. Its
/// rules answer 501 for a value they have no answer for, with the rows already written.
pub(super) fn validates_late(body: &[Stmt]) -> Option<(usize, u32)> {
    let mut written = false;
    body.iter().enumerate().find_map(|(i, s)| {
        late_validate(std::slice::from_ref(s), &mut written).map(|line| (i, line))
    })
}

/// The line of the first one in `body`, which starts with rows `written` or not.
fn late_validate(body: &[Stmt], written: &mut bool) -> Option<u32> {
    for s in body {
        match s {
            Stmt::If {
                line,
                branches,
                otherwise,
            } => {
                let mut after = *written;
                for (cond, body) in branches {
                    if let Some(at) = in_expr(*line, cond, written) {
                        return Some(at);
                    }
                    let mut inside = *written;
                    if let Some(at) = late_validate(body, &mut inside) {
                        return Some(at);
                    }
                    after |= *written || (inside && !ends(body));
                }
                if let Some(body) = otherwise {
                    let mut inside = *written;
                    if let Some(at) = late_validate(body, &mut inside) {
                        return Some(at);
                    }
                    after |= inside && !ends(body);
                }
                *written = after;
            }
            // The second round comes after the first one's writes.
            Stmt::Foreach {
                line,
                subject: head,
                body,
                ..
            }
            | Stmt::While {
                line,
                cond: head,
                body,
            } => {
                if let Some(at) = in_expr(*line, head, written) {
                    return Some(at);
                }
                for _ in 0..2 {
                    if let Some(at) = late_validate(body, written) {
                        return Some(at);
                    }
                }
            }
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                let blocks = std::iter::once(body)
                    .chain(catches.iter().map(|c| &c.body))
                    .chain(finally);
                for body in blocks {
                    if let Some(at) = late_validate(body, written) {
                        return Some(at);
                    }
                }
            }
            Stmt::Expr(line, e) | Stmt::Return(line, Some(e)) => {
                if let Some(at) = in_expr(*line, e, written) {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// The same in an expression at `line`: the values a write takes are validated before it, and a
/// closure's statements run in their order.
fn in_expr(line: u32, e: &Expr, written: &mut bool) -> Option<u32> {
    let mut found = None;
    let mut closures = false;
    let mut writes = false;
    php::visit_expr(e, &mut |x| match x {
        Expr::Closure(c) if found.is_none() => {
            closures = true;
            let mut inside = *written;
            found = late_validate(&c.body, &mut inside);
            writes |= inside;
        }
        Expr::MethodCall { object, method, .. } => {
            // One in a closure was looked at with the closure's own writes.
            if *written
                && !closures
                && found.is_none()
                && method == "validate"
                && is_request(object)
            {
                found = Some(line);
            }
            writes |= writes_named(method);
        }
        Expr::StaticCall { method, .. } => writes |= writes_named(method),
        _ => {}
    });
    *written |= writes;
    found
}

/// What a body translated in full does, statement by statement (`marks`), for the 501s it may
/// still answer after a write (`late.rs`). To be asked before [`check_first`] moves the ones it
/// can; `args` as there.
pub(super) fn parts(
    stmts: &[S],
    marks: &[Mark],
    param: Option<(&str, usize)>,
    after: Option<AfterWrite>,
    args: &[String],
) -> Vec<Part> {
    let valid = validated(stmts, param);
    let early = early(stmts, &valid, after.map_or(stmts.len(), |a| a.write), args);
    let mut out = Vec::new();
    for (n, m) in marks.iter().enumerate() {
        let end = marks.get(n + 1).map_or(stmts.len(), |m| m.at);
        let mut steps = Vec::new();
        for s in stmts.get(m.at..end.min(stmts.len())).unwrap_or_default() {
            each_call_in_stmts(std::slice::from_ref(s), &mut |v| {
                steps.extend(step(v, &early));
            });
        }
        steps.dedup();
        out.push(Part {
            line: m.line,
            writes: m.writes,
            first: m.first,
            flows: m.flows,
            steps,
        });
    }
    out
}

/// [`parts`] of a queued job's method, which checks nothing before its first write.
pub(super) fn job_parts(stmts: &[S], marks: &[Mark]) -> Vec<Part> {
    let mut out = parts(stmts, marks, None, None, &[]);
    for step in out.iter_mut().flat_map(|p| &mut p.steps) {
        if let Step::Stop { early, .. } | Step::Connection { early, .. } = step {
            *early = false;
        }
    }
    out
}

/// Every step of `stmts`, wherever it is, for the 501s it may answer at all (`late.rs`,
/// `anywhere`). A view apart: what fails in one is PHP's own error, a 500.
pub(crate) fn steps(stmts: &[S]) -> Vec<Step> {
    steps_but(stmts, &|_| false)
}

/// [`steps`] without the stops of what is `settled` before the body runs.
pub(crate) fn steps_but(stmts: &[S], settled: &dyn Fn(Visit<'_>) -> bool) -> Vec<Step> {
    let early = early(stmts, &[], stmts.len(), &[]);
    let mut out = Vec::new();
    each_call_in_stmts(stmts, &mut |v| {
        let step = match crate::sifted::key(v) {
            Some((value, bits, _)) => Some(Step::Key {
                text: crate::sifted::is_text(value),
                bits,
            }),
            None if matches!(v, Visit::View(_) | Visit::ViewComputed { .. }) => None,
            None => step(v, &early).or_else(|| also(v)),
        };
        let stops = matches!(step, Some(Step::Key { .. } | Step::Stop { .. }));
        if !(stops && settled(v)) {
            out.extend(step);
        }
    });
    out
}

/// The stop at `v` that is no operation's.
fn also(v: Visit<'_>) -> Option<Step> {
    let (why, proof) = crate::sifted::also(v)?;
    Some(Step::Stop {
        why: why.to_owned(),
        early: false,
        proof,
    })
}

/// The step of one place of a body, wherever it stands; a view is one here.
pub(crate) fn step_of(v: Visit<'_>) -> Option<Step> {
    match crate::sifted::key(v) {
        Some((value, bits, _)) => Some(Step::Key {
            text: crate::sifted::is_text(value),
            bits,
        }),
        None => step(v, &early(&[], &[], 0, &[])).or_else(|| also(v)),
    }
}

fn step(v: Visit<'_>, early: &Early<'_>) -> Option<Step> {
    if let Some(key) = set_connection(v) {
        return Some(Step::Connection {
            key: key.to_owned(),
            early: true,
        });
    }
    match v {
        Visit::Expr(E::Island { value, back, .. }) => {
            return Some(Step::Island(Island::Value(value.clone(), *back)));
        }
        Visit::Stmt(S::Island { block, muts, .. }) => {
            return Some(Step::Island(Island::Block(block.clone(), muts.clone())));
        }
        Visit::Expr(E::Service {
            class,
            method,
            returns: returns @ ("json" | "str"),
            ..
        }) => {
            return Some(Step::Result {
                member: crate::php_ir::member_key(&class.fqn, &method.php),
                json: *returns == "json",
            });
        }
        _ => {}
    }
    Some(match v {
        Visit::Call { function, .. } => Step::Call(function.to_owned()),
        Visit::Service(member) => Step::Service(member.to_owned()),
        Visit::View(name) => Step::Stop {
            why: format!("the view `{name}`, whose own values may stop it"),
            early: false,
            proof: Proof::None,
        },
        Visit::ViewComputed { .. } => Step::Stop {
            why: "a view whose name is computed".to_owned(),
            early: false,
            proof: Proof::None,
        },
        Visit::Reads(model) | Visit::Rows(model) => Step::Rows {
            model: model.to_owned(),
            path: String::new(),
        },
        Visit::Loads { model, path } | Visit::RowsOf { model, path } => Step::Rows {
            model: model.to_owned(),
            path: path.to_owned(),
        },
        Visit::Var(ty) => Step::Rows {
            model: shown(ty)?.to_owned(),
            path: String::new(),
        },
        Visit::Op { op, args } => Step::Stop {
            why: crate::late::why(op)?.to_owned(),
            early: conversion(op, args, early, &mut 0).is_some(),
            proof: Proof::of(op, args),
        },
        Visit::Dispatch(AppS::Dispatch { path, .. }) => {
            Step::Job(path.rsplit("::").next().unwrap_or(path).to_owned())
        }
        Visit::Http => Step::Http,
        Visit::OwnConnection(_)
        | Visit::Moved(_)
        | Visit::MovedCall(_)
        | Visit::HookCall { .. }
        | Visit::Expr(_)
        | Visit::Stmt(_)
        | Visit::Query(_)
        | Visit::Read(_)
        | Visit::Login
        | Visit::Dispatch(_)
        | Visit::Leaves(_) => return None,
    })
}

/// The model whose rows a value of `ty` holds.
fn shown(ty: &Ty) -> Option<&str> {
    match ty {
        Ty::Model(m)
        | Ty::OptModel(m)
        | Ty::Models(m)
        | Ty::KeyedModels(m)
        | Ty::Groups(m)
        | Ty::Page(m) => Some(m),
        Ty::Opt(ty) => shown(ty),
        _ => None,
    }
}

/// Checks what the statements after the first write read, before it. `param`: the validated argument
/// of the handler and the first statement after the route's bindings. `args`: the function's own
/// parameters.
pub(super) fn check_first(
    stmts: &mut Vec<S>,
    param: Option<(&str, usize)>,
    after: AfterWrite,
    args: &[String],
) {
    let valid = validated(stmts, param);
    // (the statement they come before, the checks).
    let mut checks: Vec<(usize, Vec<S>)> = conversions(stmts, &valid, after, args);
    for (k, (var, at)) in valid.iter().enumerate() {
        let end = valid[k + 1..]
            .iter()
            .find(|(v, _)| v == var)
            .map_or(stmts.len(), |(_, next)| *next);
        let read = &stmts[(*at).max(after.reads).min(end)..end];
        checks.push((*at, types_read(read, var)));
    }
    // The types come before the conversions of the values.
    checks.reverse();
    checks.sort_by_key(|(at, _)| *at);
    for (at, checks) in checks.into_iter().rev() {
        stmts.splice(at..at, checks);
    }
    // The rest of a body that runs in a tenant.
    let inside = AfterWrite { write: 0, reads: 0 };
    for s in stmts {
        match s {
            S::InTenant { body, .. } => check_first(body, None, inside, &[]),
            S::App(a) => {
                if let AppS::InTenant { body, .. } = &mut **a {
                    check_first(body, None, inside, &[]);
                }
            }
            _ => {}
        }
    }
}

/// The validated variables, each with the first statement after its validation, in order.
fn validated(stmts: &[S], param: Option<(&str, usize)>) -> Vec<(String, usize)> {
    let mut valid: Vec<(String, usize)> = param
        .into_iter()
        .map(|(var, at)| (var.to_owned(), at))
        .collect();
    for (i, s) in stmts.iter().enumerate() {
        if let S::Let {
            name,
            value: E::App(a),
            ..
        } = s
            && matches!(&**a, AppE::Validated { .. })
        {
            valid.push((name.clone(), i + 1));
        }
    }
    valid
}

/// What is known before the statement `write`, the first that may write.
fn early<'a>(
    stmts: &'a [S],
    valid: &'a [(String, usize)],
    write: usize,
    args: &'a [String],
) -> Early<'a> {
    // The names bound again after the write, wherever in a statement.
    let later = format!("{:?}", &stmts[write.min(stmts.len())..]);
    let bound = stmts[..write.min(stmts.len())]
        .iter()
        .filter_map(|s| match s {
            S::Let { name, .. } => Some(name),
            _ => None,
        });
    let vars: BTreeSet<&str> = args
        .iter()
        .chain(bound)
        .map(String::as_str)
        .filter(|v| {
            !later.contains(&format!("name: {v:?}")) && !later.contains(&format!("var: {v:?}"))
        })
        .collect();
    Early {
        valid,
        vars,
        locale: !later.contains("SetLocale("),
    }
}

/// The conversions the statements after a write run, each with the statement it can run before: the
/// first one that may write, or the one after its validation where that comes later.
fn conversions(
    stmts: &[S],
    valid: &[(String, usize)],
    after: AfterWrite,
    args: &[String],
) -> Vec<(usize, Vec<S>)> {
    let write = after.write.min(stmts.len());
    let reads = after.reads.min(stmts.len());
    let early = early(stmts, valid, write, args);
    let mut out: Vec<(usize, Vec<S>)> = Vec::new();
    each_call_in_stmts(&stmts[reads..], &mut |v| {
        let mut at = write;
        let call = match v {
            Visit::Op { op, args } => conversion(op, args, &early, &mut at),
            v => set_connection(v).map(|key| php("connection_named", vec![E::Str(key.to_owned())])),
        };
        let Some(call) = call else {
            return;
        };
        let check = S::Expr(php("only_stops", vec![call]));
        match out.iter_mut().find(|(a, _)| *a == at) {
            Some((_, checks)) if checks.contains(&check) => {}
            Some((_, checks)) => checks.push(check),
            None => out.push((at, vec![check])),
        }
    });
    out
}

/// The setting that names the connection a query uses: whether it has a name, and the one the
/// generated application knows, is seen when the application runs.
pub(crate) fn set_connection(v: Visit<'_>) -> Option<&str> {
    let name = match v {
        Visit::Query(q) => q.connection.as_deref(),
        Visit::Expr(E::OnConnection(name, _)) => Some(name.as_str()),
        Visit::Expr(E::App(a)) => match &**a {
            AppE::Upsert(u) => u.connection.as_deref(),
            _ => None,
        },
        Visit::Stmt(S::App(a)) => match &**a {
            AppS::DraftSave(d) => d.connection.as_deref(),
            _ => None,
        },
        _ => None,
    };
    name?.strip_prefix("config:")
}

fn php(op: &'static str, args: Vec<E>) -> E {
    E::App(Box::new(AppE::Php { op, args }))
}

/// What a body knows before its first write.
struct Early<'a> {
    valid: &'a [(String, usize)],
    vars: BTreeSet<&'a str>,
    /// The request's locale stays what it is.
    locale: bool,
}

impl Early<'_> {
    /// The text `e` as it can be read before the first write. An array in it is PHP's error at PHP's
    /// place, not one here.
    fn text(&self, e: &E, at: &mut usize) -> Option<E> {
        match e {
            E::Format(parts) => {
                let parts: Option<_> = parts.iter().map(|p| self.text(p, at)).collect();
                parts.map(E::Format)
            }
            E::App(a) => match &**a {
                AppE::Php {
                    op: "json_text",
                    args,
                } => Some(php("plain_text", vec![self.value(args.first()?, at)?.0])),
                AppE::Php {
                    op: "query_cast",
                    args,
                } if matches!(args.as_slice(), [E::App(read), E::Str(_)] if matches!(&**read, AppE::QueryParam(_))) => {
                    Some(e.clone())
                }
                _ => None,
            },
            E::UnwrapOr(read, default)
                if matches!(&**read, E::App(q) if matches!(&**q, AppE::QueryParam(_)))
                    && matches!(&**default, E::Str(_)) =>
            {
                Some(e.clone())
            }
            e => self.value(e, at).filter(|(_, o)| !o).map(|(e, _)| e),
        }
    }

    /// The line a text needs, asked for before the first write: what its key names, whatever its
    /// replacements are.
    fn line(&self, line: &E, at: &mut usize) -> Option<E> {
        let E::Trans { key, locale, .. } = line else {
            return None;
        };
        let locale = match locale {
            Some(l) => Some(Box::new(self.text(l, at)?)),
            None => self.locale.then_some(None)?,
        };
        Some(E::Trans {
            key: Box::new(self.text(key, at)?),
            replace: Vec::new(),
            locale,
            json: true,
        })
    }

    /// `e` as it can be read before the first write, a value that isn't there as null, and whether
    /// its type is an optional one. `at` moves behind the validation it reads.
    fn value(&self, e: &E, at: &mut usize) -> Option<(E, bool)> {
        match e {
            E::InputField(of, key, ty, read, _) => {
                let E::Var(var, _) = &**of else {
                    return None;
                };
                let mut found = self.valid.iter().filter(|(v, _)| v == var);
                let (Some((_, from)), None) = (found.next(), found.next()) else {
                    return None;
                };
                *at = (*at).max(*from);
                let (ty, optional) = match ty {
                    Ty::Json => (Ty::Json, false),
                    Ty::Opt(_) => (ty.clone(), true),
                    ty => (Ty::Opt(Box::new(ty.clone())), true),
                };
                Some((
                    E::InputField(of.clone(), key.clone(), ty, *read, true),
                    optional,
                ))
            }
            E::UnwrapOr(value, default) => {
                self.value(value, at)?;
                let plain = matches!(&**default, E::Str(_) | E::Int(_) | E::Bool(_));
                plain.then(|| (e.clone(), false))
            }
            E::Var(name, ty) => self
                .vars
                .contains(name.as_str())
                .then(|| (e.clone(), matches!(ty, Ty::Opt(_)))),
            E::Str(_) | E::Int(_) | E::Bool(_) => Some((e.clone(), false)),
            E::App(a) => match &**a {
                AppE::InputValue(_) => Some((e.clone(), false)),
                AppE::Php {
                    op:
                        op @ ("sent_value" | "sent_or" | "sent_or_int" | "sent_or_list"
                        | "input_text_or"),
                    args,
                } => {
                    for a in args {
                        self.value(a, at)?;
                    }
                    Some((e.clone(), *op == "input_text_or"))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

/// The operation `op` on what is known before the first write, null passing, where it is one that
/// may answer 501 for its value.
fn conversion(op: &str, args: &[E], early: &Early<'_>, at: &mut usize) -> Option<E> {
    if op == "trans_text" {
        return Some(php("trans_text", vec![early.line(args.first()?, at)?]));
    }
    let (plain, optional) = match op {
        "int_from_text" | "opt_int_from_text" => ("int_from_text", "opt_int_from_text"),
        "enum_from_text" | "opt_enum_from_text" => ("enum_from_text", "opt_enum_from_text"),
        "date_from_text" | "opt_date_from_text" => ("date_from_text", "opt_date_from_text"),
        "date_cast_from_text" | "opt_date_cast_from_text" => {
            ("date_cast_from_text", "opt_date_cast_from_text")
        }
        "uncast_time_text" | "opt_uncast_time_text" => ("uncast_time_text", "opt_uncast_time_text"),
        "decimal_sent" | "opt_decimal_sent" => ("opt_decimal_sent", "opt_decimal_sent"),
        "float_sent" | "opt_float_sent" => ("opt_float_sent", "opt_float_sent"),
        "hashed_fits" | "opt_hashed_fits" => ("hashed_fits", "opt_hashed_fits"),
        "sent_int" | "sent_opt_int" => ("sent_opt_int", "sent_opt_int"),
        "sent_text" | "sent_opt_text" => ("sent_opt_text", "sent_opt_text"),
        "sent_bool" | "sent_opt_bool" => ("sent_opt_bool", "sent_opt_bool"),
        "input_text_or" => ("input_text_or", "input_text_or"),
        "hash_make" => ("password_fits", "password_fits"),
        "pivot_attach" | "pivot_detach" | "pivot_sync" | "pivot_keep" | "pivot_toggle" => {
            let ids = args.last()?;
            // validated('ids', []): retain the same empty-list default at the probe.
            let ids = if let E::App(a) = ids
                && let AppE::Php {
                    op: "json_or",
                    args,
                } = &**a
                && let [
                    field @ E::InputField(_, _, Ty::Json, ..),
                    E::JsonArray(empty),
                ] = args.as_slice()
                && empty.is_empty()
            {
                php(
                    "json_or",
                    vec![early.value(field, at)?.0, E::JsonArray(Vec::new())],
                )
            } else {
                early.value(ids, at)?.0
            };
            return Some(php("ids_fit", vec![ids]));
        }
        _ => return None,
    };
    let (first, rest) = args.split_first()?;
    if matches!(first, E::Str(_) | E::Int(_) | E::Bool(_)) {
        return None;
    }
    let (first, is_optional) = early.value(first, at)?;
    let mut all = vec![first];
    for a in rest {
        all.push(early.value(a, at)?.0);
    }
    Some(php(if is_optional { optional } else { plain }, all))
}

/// A statement for each type `stmts` read a field of `var` as. A value that isn't there, or is
/// null, passes: the code may ask for it first.
fn types_read(stmts: &[S], var: &str) -> Vec<S> {
    let mut reads: Vec<E> = Vec::new();
    each_call_in_stmts(stmts, &mut |v| {
        let Visit::Read(E::InputField(of, key, ty, read, _)) = v else {
            return;
        };
        let ty = match ty {
            Ty::Opt(ty) => ty,
            ty => ty,
        };
        if !matches!(&**of, E::Var(v, _) if v == var)
            || *read == InputRead::Raw
            || !matches!(ty, Ty::Str | Ty::Int | Ty::Float | Ty::Bool)
        {
            return;
        }
        let ty = Ty::Opt(Box::new(ty.clone()));
        let check = E::InputField(of.clone(), key.clone(), ty, *read, true);
        if !reads.contains(&check) {
            reads.push(check);
        }
    });
    reads.into_iter().map(S::Expr).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pivot_ids_with_an_empty_list_default_are_checked_after_validation() {
        let field = E::InputField(
            Box::new(E::Var("form".into(), Ty::Input("Update".into()))),
            "tags".into(),
            Ty::Json,
            InputRead::Exact,
            true,
        );
        let ids = php("json_or", vec![field, E::JsonArray(vec![])]);
        let valid = [("form".into(), 2)];
        let mut at = 0;
        let check = conversion(
            "pivot_sync",
            std::slice::from_ref(&ids),
            &early(&[], &valid, 0, &[]),
            &mut at,
        );
        assert_eq!(check, Some(php("ids_fit", vec![ids.clone()])));
        assert_eq!(at, 2);
        assert_eq!(
            conversion("pivot_sync", &[ids], &early(&[], &[], 0, &[]), &mut at),
            None
        );
    }
}
