//! Queued jobs, console commands and policies: each PHP class becomes its laravel-rust 0.1.5
//! counterpart (`#[job]` on a `Queueable` struct, a `#[command]` function, a `#[policy]` impl;
//! laravel-rust docs/queues.md, docs/console.md, docs/authorization.md), with the method bodies
//! translated by the handler rules ([`crate::body::translate_worker`]). A body that isn't
//! translated in full fails closed: a job and a command return an error, a policy denies.
//!
//! A job's and a command's `handle()` see the app the way a handler does (v0.9): the app's own
//! methods (`src/app_code.rs`), the translated services, and the services the container injects
//! into the command's constructor or into `handle()` (`handle(Importer $importer)`), resolved as
//! a handler's injected parameters are. The console's output, the `File` facade, the paths
//! helpers and a job's attempts are `body_worker.rs`'s.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::body::{self, Mode, S, Ty};
use crate::facts::Facts;
use crate::hooks;
use crate::ir;
use crate::names;
use crate::php::{self, ClassKind, Expr};
use crate::report::{Coverage, Gap, GapClass, Kind, Status, Unit};
use crate::routes::{Fields, Relations};

pub struct Output {
    pub jobs: Vec<ir::Job>,
    pub commands: Vec<ir::Command>,
    pub policies: Vec<ir::Policy>,
    pub units: Vec<Unit>,
    pub coverage: Coverage,
}

/// What a class is to this module.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Job,
    Command,
    Policy,
}

fn role(class: &php::Class, file: &str) -> Option<Role> {
    if class.kind != ClassKind::Class {
        return None;
    }
    if class
        .implements
        .iter()
        .any(|i| i.ends_with("ShouldQueue") || i.ends_with("ShouldQueueAfterCommit"))
    {
        return Some(Role::Job);
    }
    if class
        .extends
        .as_deref()
        .is_some_and(|e| e.ends_with("Console\\Command") || e == "Command")
    {
        // A command without a literal `$signature` isn't one this module generates.
        return matches!(
            class.property("signature").and_then(|p| p.default.as_ref()),
            Some(Expr::Str(_))
        )
        .then_some(Role::Command);
    }
    let base = names::basename(&class.fqn);
    (base.ends_with("Policy") && file.starts_with("app/Policies")).then_some(Role::Policy)
}

/// The files of `app/Jobs`, `app/Console/Commands` and `app/Policies`, parsed, in path order.
fn files(facts: &Facts) -> Vec<(String, Rc<php::File>)> {
    let mut files: Vec<String> = Vec::new();
    for dir in ["app/Jobs", "app/Console/Commands", "app/Policies"] {
        files.extend(facts.php_files_in(dir));
    }
    files.sort();
    files
        .into_iter()
        .filter_map(|f| facts.parse(&f).map(|p| (f, p)))
        .collect()
}

/// The classes this module generates (jobs, commands with a literal `$signature`, policies):
/// the services translator leaves them alone.
pub fn owned(facts: &Facts) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (file, parsed) in files(facts) {
        for class in &parsed.classes {
            if role(class, &file).is_some() {
                out.insert(class.fqn.clone());
            }
        }
    }
    out
}

/// The jobs, commands and policies. `app`: the app-level rules the handlers use (the app's own
/// methods, the translated services); jobs and commands are translated with them.
pub fn analyze(
    facts: &Facts,
    structs: &BTreeMap<String, String>,
    fields: &Fields,
    relations: &Relations,
    app: Option<&body::AppCtx<'_>>,
) -> Output {
    let mut out = Output {
        jobs: Vec::new(),
        commands: Vec::new(),
        policies: Vec::new(),
        units: Vec::new(),
        coverage: Coverage::default(),
    };
    let route_names = BTreeMap::new();
    let mut modules = BTreeSet::new();
    for (file, parsed) in files(facts) {
        for class in &parsed.classes {
            let Some(role) = role(class, &file) else {
                continue;
            };
            let worker = role != Role::Policy;
            let ctx = |mode: Mode, this_props: BTreeMap<String, (body::ThisProp, Ty)>| body::Ctx {
                structs,
                fields: fields.clone(),
                relations: relations.clone(),
                route_names: &route_names,
                views: None,
                mode,
                this_props,
                file: file.clone(),
                lang: Some(&facts.lang().lang),
                services: if worker {
                    app.and_then(|a| a.services)
                } else {
                    None
                },
                // A command is built by the container: its constructor's services are injected.
                // A job's constructor takes its payload.
                injected: if role == Role::Command {
                    body::injected(class)
                } else {
                    BTreeMap::new()
                },
                app: if worker { app } else { None },
                class: worker.then(|| class.fqn.clone()),
                returns: None,
                global: false,
                tenant_routes: true,
                host_params: Vec::new(),
            };
            let base = names::basename(&class.fqn).to_owned();
            let module = names::unique(names::ident(&base), &mut modules);
            // Default-deny (`attributes::unread_in_chain`): an attribute the generator doesn't
            // read stops the class as a gap does: a job's or a command's `handle()` fails, a
            // policy's abilities deny.
            let attrs = crate::attributes::gaps(
                &crate::attributes::unread_in_chain(facts, &class.fqn, crate::attributes::ALLOWED),
                &format!("{file}:{}", class.line),
            );
            match role {
                Role::Job => {
                    let tenancy = app.and_then(|a| a.queue_tenancy.clone());
                    let (job, unit, counts) =
                        job(facts, class, &file, &module, structs, &ctx, tenancy, attrs);
                    // A body that isn't translated isn't written: `handle()` fails and
                    // nothing of it runs.
                    let translated = if job.body.is_some() {
                        counts.translated
                    } else {
                        0
                    };
                    out.coverage.methods_total += 1;
                    out.coverage.expressions_total += counts.expressions;
                    out.coverage.expressions_translated += translated;
                    if job.body.is_some() {
                        out.coverage.methods_translated += 1;
                    }
                    let unit = crate::report::counts(
                        unit,
                        1,
                        usize::from(job.body.is_some()),
                        counts.expressions,
                        translated,
                    );
                    out.jobs.push(job);
                    out.units.push(unit);
                }
                Role::Command => {
                    let Some((command, unit, counts)) =
                        command(class, &file, &module, structs, &ctx, attrs)
                    else {
                        continue;
                    };
                    // A body that isn't translated isn't written: `handle()` fails and
                    // nothing of it runs.
                    let translated = if command.body.is_some() {
                        counts.translated
                    } else {
                        0
                    };
                    out.coverage.methods_total += 1;
                    out.coverage.expressions_total += counts.expressions;
                    out.coverage.expressions_translated += translated;
                    if command.body.is_some() {
                        out.coverage.methods_translated += 1;
                    }
                    let unit = crate::report::counts(
                        unit,
                        1,
                        usize::from(command.body.is_some()),
                        counts.expressions,
                        translated,
                    );
                    out.commands.push(command);
                    out.units.push(unit);
                }
                Role::Policy => {
                    let (policy, unit) = policy(
                        class,
                        &file,
                        &module,
                        structs,
                        &ctx,
                        &mut out.coverage,
                        attrs,
                        app,
                    );
                    out.policies.push(policy);
                    out.units.push(unit);
                }
            }
        }
    }
    calls_between_commands(&mut out);
    out
}

/// A command that runs another one (`$this->call('x')`, `callSilently`) runs that command's
/// translated `run`: each call gets the other command's module and arguments; when the other one
/// isn't translated (or isn't the app's), or the arguments don't fit its signature, the caller
/// isn't translated either. Repeated until nothing changes (a chain of calls).
fn calls_between_commands(out: &mut Output) {
    loop {
        let table: Vec<ir::Command> = out.commands.clone();
        let mut changed = false;
        for c in &mut out.commands {
            let Some(stmts) = c.body.as_mut() else {
                continue;
            };
            let mut problems: Vec<(u32, String)> = Vec::new();
            body::worker::calls_mut(stmts, &mut |w| {
                let body::worker::WorkerS::CallCommand {
                    name,
                    args,
                    line,
                    target,
                    ..
                } = w
                else {
                    return;
                };
                match table.iter().find(|t| t.name == *name) {
                    Some(callee) if callee.body.is_some() => {
                        match body::worker::call_arguments(callee, args) {
                            Ok(a) => *target = Some((callee.module.clone(), a)),
                            Err(why) => problems.push((*line, why)),
                        }
                    }
                    _ => problems.push((
                        *line,
                        format!("`{name}`: not one of the app's commands translated in full"),
                    )),
                }
            });
            if problems.is_empty() {
                continue;
            }
            let file = c
                .source
                .rsplit_once(':')
                .map_or(c.source.as_str(), |(f, _)| f)
                .to_owned();
            for (line, why) in problems {
                c.gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "call of a command that isn't translated".to_owned(),
                    location: Some(format!("{file}:{line}")),
                    evidence: why,
                    bridge: None,
                });
            }
            c.body = None;
            changed = true;
            out.coverage.methods_translated = out.coverage.methods_translated.saturating_sub(1);
            let id = format!("command:{}", c.name);
            if let Some(u) = out.units.iter_mut().find(|u| u.id == id) {
                u.status = Status::Partial;
                u.gaps = c.gaps.clone();
                u.reasons = vec!["the command fails until its body is translated".to_owned()];
                u.details
                    .insert("methods_translated".to_owned(), serde_json::json!(0));
                u.details
                    .insert("expressions_translated".to_owned(), serde_json::json!(0));
            }
        }
        if !changed {
            break;
        }
    }
}

/// A PHP type hint as a job field's type (a scalar, an array or one of the app's models).
pub(crate) fn field_type(
    hint: Option<&str>,
    nullable: bool,
    structs: &BTreeMap<String, String>,
) -> Option<Ty> {
    let ty = match hint? {
        "int" => Ty::Int,
        "string" => Ty::Str,
        "bool" => Ty::Bool,
        "float" => Ty::Float,
        "array" => Ty::Json,
        h => Ty::Model(structs.get(h)?.clone()),
    };
    Some(if nullable { Ty::Opt(Box::new(ty)) } else { ty })
}

type MakeCtx<'c, 'a> = dyn Fn(Mode, BTreeMap<String, (body::ThisProp, Ty)>) -> body::Ctx<'a> + 'c;

/// The parameters of a job's or command's `handle()`, which the container resolves
/// (`Container::call`): the app's classes and the framework services `body_worker.rs`
/// translates, by variable; the others are gaps.
fn injected_params(
    h: &php::FunctionLike,
    file: &str,
    structs: &BTreeMap<String, String>,
    gaps: &mut Vec<Gap>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for p in &h.params {
        let hint = p.hint.as_deref().unwrap_or("").trim_start_matches('\\');
        let app_class = (hint.starts_with("App\\") || hint.starts_with("Modules\\"))
            && !structs.contains_key(hint);
        if app_class || body::worker::injectable(hint) {
            out.insert(p.name.clone(), hint.to_owned());
        } else {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "service injected into handle()".to_owned(),
                location: Some(format!("{file}:{}", h.line)),
                evidence: format!(
                    "`{} ${}`: neither one of the app's classes nor a framework service the generator translates",
                    if hint.is_empty() { "untyped" } else { hint },
                    p.name
                ),
                bridge: None,
            });
        }
    }
    out
}

/// An integer PHP computes from literals and the class's own constants (`self::BASE * 4`):
/// `Err(true)` when it reads the job object (`$this`), `Err(false)` for anything else.
fn fold_int(class: &php::Class, e: &Expr, depth: u8) -> Result<i64, bool> {
    if depth > 8 {
        return Err(false);
    }
    match e {
        Expr::Int(n) => Ok(*n),
        Expr::Unary(php::UnOp::Neg, x) => fold_int(class, x, depth + 1)?.checked_neg().ok_or(false),
        Expr::Unary(php::UnOp::Plus, x) => fold_int(class, x, depth + 1),
        Expr::Binary(op @ (php::BinOp::Add | php::BinOp::Sub | php::BinOp::Mul), l, r) => {
            let (a, b) = (
                fold_int(class, l, depth + 1)?,
                fold_int(class, r, depth + 1)?,
            );
            match op {
                php::BinOp::Add => a.checked_add(b),
                php::BinOp::Sub => a.checked_sub(b),
                _ => a.checked_mul(b),
            }
            .ok_or(false)
        }
        Expr::ClassConst(owner, name)
            if matches!(owner.as_str(), "self" | "static") || *owner == class.fqn =>
        {
            match class.constants.iter().find(|(n, _)| n == name) {
                Some((_, v)) => fold_int(class, v, depth + 1),
                None => Err(false),
            }
        }
        _ => {
            let mut this = false;
            php::visit_expr(e, &mut |x| {
                if matches!(x, Expr::Var(v) if v == "this") {
                    this = true;
                }
            });
            Err(this)
        }
    }
}

/// `backoff()` / `$backoff` folded into numbers: one number or a list.
fn fold_list(class: &php::Class, e: &Expr) -> Result<Vec<i64>, bool> {
    match e {
        Expr::Array(items) => items
            .iter()
            .map(|i| match &i.key {
                None if !i.spread => fold_int(class, &i.value, 0),
                _ => Err(false),
            })
            .collect(),
        other => fold_int(class, other, 0).map(|n| vec![n]),
    }
}

/// `$backoff` or a `backoff()` whose value PHP computes from literals and the class's constants:
/// the delays in seconds (empty: the job has none).
fn backoff(class: &php::Class, file: &str, gaps: &mut Vec<Gap>) -> Vec<i64> {
    if let Some(m) = class.method("backoff") {
        let folded = match m.body.as_slice() {
            [php::Stmt::Return(_, Some(e))] => fold_list(class, e),
            _ => Err(false),
        };
        match folded {
            Ok(list) => return list,
            // PHP calls `backoff()` on each dispatched job (`Queue::createObjectPayload` stores
            // `getJobBackoff($job)` in its payload); laravel-rust's options are the job type's.
            Err(true) => gaps.push(Gap {
                class: GapClass::NoEquivalent,
                construct: "job backoff computed from the job's own state".to_owned(),
                location: Some(format!("{file}:{}", m.line)),
                evidence: "PHP evaluates `backoff()` for each dispatched job (Laravel 13 `Queue::createObjectPayload` and `getJobBackoff($job)`). The generator cannot represent a backoff that depends on the individual job.".to_owned(),
                bridge: None,
            }),
            Err(false) => gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "job backoff computed at run time".to_owned(),
                location: Some(format!("{file}:{}", m.line)),
                evidence: "The generator expects a single `return` in `backoff()` that yields an integer or a list of integers. Use integer literals, the class's constants and the operators `+`, `-` and `*`.".to_owned(),
                bridge: None,
            }),
        }
        return Vec::new();
    }
    let Some(p) = class.property("backoff") else {
        return Vec::new();
    };
    match &p.default {
        None | Some(Expr::Null) => Vec::new(),
        Some(e) => fold_list(class, e).unwrap_or_else(|_| {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "job option that isn't mapped".to_owned(),
                location: Some(format!("{file}:{}", p.line)),
                evidence: "`$backoff` other than a number or a list of numbers".to_owned(),
                bridge: None,
            });
            Vec::new()
        }),
    }
}

/// A job's `middleware()`: Laravel's own job middleware has no laravel-rust 0.1.5 counterpart (a);
/// the app's own classes aren't translated yet; an empty list is none.
fn job_middleware(class: &php::Class, file: &str, gaps: &mut Vec<Gap>) {
    let Some(m) = class.method("middleware") else {
        return;
    };
    if let [php::Stmt::Return(_, Some(Expr::Array(items)))] = m.body.as_slice()
        && items.is_empty()
    {
        return;
    }
    let mut laravel = Vec::new();
    for s in &m.body {
        php::visit_stmt(s, &mut |x| {
            if let Expr::New { class: c, .. } = x
                && c.trim_start_matches('\\')
                    .starts_with("Illuminate\\Queue\\Middleware\\")
            {
                laravel.push(names::basename(c).to_owned());
            }
        });
    }
    if laravel.is_empty() {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "job middleware of the app's own".to_owned(),
            location: Some(format!("{file}:{}", m.line)),
            evidence:
                "The generator cannot translate the app's middleware classes into job middleware."
                    .to_owned(),
            bridge: None,
        });
        return;
    }
    laravel.sort();
    laravel.dedup();
    gaps.push(Gap {
        class: GapClass::NoEquivalent,
        construct: "Laravel's job middleware".to_owned(),
        location: Some(format!("{file}:{}", m.line)),
        evidence: format!(
            "The generator has no equivalent for these `Illuminate\\Queue\\Middleware` classes (`{}`).",
            laravel.join("`, `")
        ),
        bridge: None,
    });
}

/// What PHP reads of a job beside its `handle()`, by name (Laravel 13 `Queue::createObjectPayload`,
/// `CallQueuedHandler`, `Dispatcher::dispatchToQueue`).
const JOB_METHODS: [&str; 6] = [
    "tries",
    "backoff",
    "retryUntil",
    "middleware",
    "failed",
    "queue",
];
const JOB_PROPERTIES: [&str; 10] = [
    "tries",
    "maxExceptions",
    "timeout",
    "failOnTimeout",
    "backoff",
    "retryUntil",
    "deleteWhenMissingModels",
    "shouldBeEncrypted",
    "countCrashesAsExceptions",
    "middleware",
];
/// The ones the job's unit is generated from where the class itself declares them.
const JOB_READ: [&str; 6] = [
    "tries",
    "maxExceptions",
    "timeout",
    "failOnTimeout",
    "backoff",
    "deleteWhenMissingModels",
];

/// The job's options and hooks that aren't read: from a trait or a parent, from one whose source
/// the app hasn't got, set by its constructor, or one the generator has no use for.
fn job_hooks(facts: &Facts, class: &php::Class, file: &str, gaps: &mut Vec<Gap>) {
    const ELSEWHERE: &str = "job option or hook from a trait or a parent class";
    let mut unread = BTreeSet::new();
    let mut add = |construct: &str, location: String, evidence: String| {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: construct.to_owned(),
            location: Some(location),
            evidence,
            bridge: None,
        });
    };
    let members = (JOB_METHODS.iter().map(|m| hooks::Member::Method(m)))
        .chain(JOB_PROPERTIES.iter().map(|p| hooks::Member::Property(p)));
    for member in members {
        let read = match member {
            hooks::Member::Method(name) => !matches!(name, "tries" | "queue"),
            hooks::Member::Property(name) => {
                JOB_READ.contains(&name) && class.property(name).is_some()
            }
        };
        match hooks::find(facts, &class.fqn, member, hooks::JOB) {
            hooks::Found::Absent => {}
            hooks::Found::Own(p) => {
                if !read && !(p.inert && matches!(member, hooks::Member::Property(_))) {
                    add("job option that isn't mapped", p.at, format!("`{member}`"));
                }
            }
            hooks::Found::Elsewhere(places) => {
                if let Some(p) = places
                    .iter()
                    .find(|p| !(p.inert && matches!(member, hooks::Member::Property(_))))
                {
                    add(
                        ELSEWHERE,
                        p.at.clone(),
                        format!("`{member}` comes from `{}`", p.class),
                    );
                }
            }
            // Said once: it may have any of them.
            hooks::Found::Unknown(name) => {
                if unread.insert(name.clone()) {
                    add(
                        ELSEWHERE,
                        format!("{file}:{}", class.line),
                        format!("`{name}` isn't in the app's source and may have one"),
                    );
                }
            }
        }
    }
    if let Some((name, at)) = hooks::set_when_built(facts, &class.fqn, &JOB_PROPERTIES) {
        add(
            "job option set when the job is built",
            at,
            format!("`${name}`"),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn job(
    facts: &Facts,
    class: &php::Class,
    file: &str,
    module: &str,
    structs: &BTreeMap<String, String>,
    ctx: &MakeCtx<'_, '_>,
    tenancy: Option<String>,
    attrs: Vec<Gap>,
) -> (ir::Job, Unit, body::Counts) {
    let name = names::type_name(names::basename(&class.fqn));
    let mut gaps = attrs;
    let mut fields = Vec::new();
    let mut props = BTreeMap::new();
    if let Some(ctor) = class.method("__construct") {
        for p in &ctor.params {
            let rust_name = names::ident(&p.name);
            match field_type(p.hint.as_deref(), p.nullable, structs) {
                Some(ty) => {
                    // PHP reads the model again on its own connection where the job runs.
                    if let Some(hint) = p.hint.as_deref()
                        && structs.contains_key(hint)
                        && crate::models::pinned(facts, hint)
                    {
                        gaps.push(Gap {
                            class: GapClass::NotYet,
                            construct: "job property: a model with a connection of its own"
                                .to_owned(),
                            location: Some(format!("{file}:{}", ctor.line)),
                            evidence: format!("`${}` (`{hint}`)", p.name),
                            bridge: None,
                        });
                    }
                    props.insert(
                        p.name.clone(),
                        (body::ThisProp::Field(rust_name.clone()), ty.clone()),
                    );
                    fields.push((rust_name, ty));
                }
                None => gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "job field of an unsupported type".to_owned(),
                    location: Some(format!("{file}:{}", ctor.line)),
                    evidence: format!("`{} ${}`", p.hint.as_deref().unwrap_or("untyped"), p.name),
                    bridge: None,
                }),
            }
        }
    }
    // The tenant's key travels in the job's data as `tenant_id` (`job_module`): a property of that
    // name would take its place.
    if tenancy.is_some() && fields.iter().any(|(f, _)| f == "tenant_id") {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "job property named `tenant_id` under stancl's `QueueTenancyBootstrapper`"
                .to_owned(),
            location: Some(file.to_owned()),
            evidence: "the generated job carries the tenant's key as `tenant_id`, where stancl's payload has it".to_owned(),
            bridge: None,
        });
    }
    job_hooks(facts, class, file, &mut gaps);
    let tries = class.property("tries").and_then(|p| match &p.default {
        None | Some(Expr::Null) => None,
        // 0 is no limit in PHP; laravel-rust and Laravel Go run such a job once.
        Some(e) => fold_int(class, e, 0).ok().filter(|n| *n > 0).or_else(|| {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "job option that isn't mapped".to_owned(),
                location: Some(format!("{file}:{}", p.line)),
                evidence: "`$tries` other than a positive number".to_owned(),
                bridge: None,
            });
            None
        }),
    });
    let backoff = backoff(class, file, &mut gaps);
    job_middleware(class, file, &mut gaps);
    // `$timeout` stops an attempt (laravel-rust `timeout`, 60 seconds by default as PHP's
    // worker's `--timeout`); `$maxExceptions` is laravel-rust's `max_errors`. A value laravel-rust
    // reads otherwise (0: no limit in PHP) stays a gap.
    let mut timeout = None;
    let mut max_exceptions = None;
    for (p, slot) in [
        ("timeout", &mut timeout),
        ("maxExceptions", &mut max_exceptions),
    ] {
        let Some(prop) = class.property(p) else {
            continue;
        };
        match prop.default.as_ref().map(|e| fold_int(class, e, 0)) {
            Some(Ok(n)) if n > 0 => *slot = Some(n),
            _ => gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "job option that isn't mapped".to_owned(),
                location: Some(format!("{file}:{}", prop.line)),
                evidence: format!("`${p}` other than a positive number"),
                bridge: None,
            }),
        }
    }
    // Options that change how the worker runs the job, not mapped yet.
    for p in ["failOnTimeout", "deleteWhenMissingModels"] {
        if let Some(prop) = class.property(p) {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "job option that isn't mapped".to_owned(),
                location: Some(format!("{file}:{}", prop.line)),
                evidence: format!("`${p}`"),
                bridge: None,
            });
        }
    }
    if let Some(method) = class.method("retryUntil") {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "job option that isn't mapped".to_owned(),
            location: Some(format!("{file}:{}", method.line)),
            evidence: "`retryUntil()`".to_owned(),
            bridge: None,
        });
    }
    let mut counts = body::Counts::default();
    // PHP's failure hook: laravel-rust's `failed`, which gets the error that failed the job
    // (docs/queues.md, "Handling failures") on a fresh instance, as PHP's worker unserializes one.
    let mut failed = None;
    let mut failed_parts = Vec::new();
    if let Some(f) = class.method("failed") {
        let var = f
            .params
            .first()
            .map_or_else(|| "cognate_exception".to_owned(), |p| p.name.clone());
        if f.params.len() > 1 {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "job failed() hook with more than the exception".to_owned(),
                location: Some(format!("{file}:{}", f.line)),
                evidence: String::new(),
                bridge: None,
            });
        } else {
            let c = ctx(Mode::Job, props.clone());
            let out = body::translate_worker(
                &c,
                f,
                vec![(var.clone(), Ty::Exc("Throwable".to_owned()))],
                BTreeMap::new(),
            );
            counts.expressions += out.counts.expressions;
            counts.translated += out.counts.translated;
            match out.body {
                Ok(_) if out.attempt => gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "job failed() hook that reads the attempt".to_owned(),
                    location: Some(format!("{file}:{}", f.line)),
                    evidence: "The generator cannot supply the attempt to the job's `failed` hook."
                        .to_owned(),
                    bridge: None,
                }),
                Ok(s) if out.runtime_gaps.is_empty() => {
                    failed = Some((var, s));
                    failed_parts = out.parts;
                }
                Ok(_) => gaps.extend(out.runtime_gaps),
                Err(g) => gaps.extend(g),
            }
        }
    }
    let mut statements = None;
    let mut runtime_gaps = Vec::new();
    let mut parts = Vec::new();
    let mut attempt = false;
    match class.method("handle") {
        Some(h) => {
            let injected = injected_params(h, file, structs, &mut gaps);
            let c = ctx(Mode::Job, props);
            let out = body::translate_worker(&c, h, Vec::new(), injected);
            counts.expressions += out.counts.expressions;
            counts.translated += out.counts.translated;
            match out.body {
                Ok(s) if gaps.is_empty() => {
                    statements = Some(s);
                    runtime_gaps = out.runtime_gaps;
                    attempt = out.attempt;
                    parts = out.parts;
                }
                Ok(_) => {}
                Err(g) => gaps.extend(g),
            }
        }
        None => gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "job without handle()".to_owned(),
            location: Some(file.to_owned()),
            evidence: String::new(),
            bridge: None,
        }),
    }
    let left = match (ctx(Mode::Job, BTreeMap::new()).app, &statements, &failed) {
        (Some(app), Some(handle), Some((_, hook))) => {
            body::thrown::after_failure(app, handle, hook)
        }
        _ => None,
    };
    if let Some(what) = left {
        let line = class.method("failed").map_or(class.line, |f| f.line);
        gaps.push(body::thrown::failed_gap(&what, format!("{file}:{line}")));
        statements = None;
    }
    let status = if statements.is_some() && runtime_gaps.is_empty() {
        Status::Generated
    } else {
        Status::Partial
    };
    let mut unit = Unit::new(Kind::Job, format!("job:{}", class.fqn), status)
        .file(format!("src/jobs/{module}.rs"))
        .source(Some(format!("{file}:{}", class.line)));
    if statements.is_none() {
        unit = unit.reason("handle() fails until its body is translated");
        unit.gaps = gaps.clone();
    } else if !runtime_gaps.is_empty() {
        unit = unit.reason(
            "The analysis covers the full body. The listed gaps identify unsupported execution paths.",
        );
        unit.gaps = runtime_gaps.clone();
    }
    let serializes_models = class.traits.iter().any(|t| {
        matches!(
            t.trim_start_matches('\\'),
            "Illuminate\\Queue\\SerializesModels" | "Illuminate\\Foundation\\Queue\\Queueable"
        )
    });
    (
        ir::Job {
            name,
            module: module.to_owned(),
            php_class: class.fqn.clone(),
            source: format!("{file}:{}", class.line),
            fields,
            tries,
            backoff,
            attempt,
            timeout,
            max_exceptions,
            failed,
            body: statements,
            gaps,
            runtime_gaps,
            parts,
            failed_parts,
            serializes_models,
            tenant: tenancy,
        },
        unit,
        counts,
    )
}

fn command(
    class: &php::Class,
    file: &str,
    module: &str,
    structs: &BTreeMap<String, String>,
    ctx: &MakeCtx<'_, '_>,
    attrs: Vec<Gap>,
) -> Option<(ir::Command, Unit, body::Counts)> {
    let signature = match class.property("signature").and_then(|p| p.default.as_ref()) {
        Some(Expr::Str(s)) => s.clone(),
        _ => return None,
    };
    let description = match class
        .property("description")
        .and_then(|p| p.default.as_ref())
    {
        Some(Expr::Str(s)) => Some(s.clone()),
        _ => None,
    };
    let mut gaps = attrs;
    let (name, args) = parse_signature(&signature);
    let mut props = BTreeMap::new();
    for a in &args {
        let key = match a.kind {
            ir::ArgKind::Positional | ir::ArgKind::OptionalPositional => {
                format!("argument:{}", a.php)
            }
            _ => format!("option:{}", a.php),
        };
        let ty = match a.kind {
            ir::ArgKind::Flag => Ty::Bool,
            ir::ArgKind::OptionalPositional | ir::ArgKind::Value => Ty::Opt(Box::new(Ty::Str)),
            _ => Ty::Str,
        };
        props.insert(
            key,
            (body::ThisProp::Var(format!("cognate_arg_{}", a.name)), ty),
        );
    }
    let mut counts = body::Counts::default();
    let mut statements = None;
    let mut runtime_gaps = Vec::new();
    match class.method("handle") {
        Some(h) => {
            let injected = injected_params(h, file, structs, &mut gaps);
            let c = ctx(Mode::Command, props);
            // A package call in a command runs as a guest, as the command has no user (v0.11):
            // a package model's write goes through the bridge (`adapter_call`).
            let calls_before = c.app.map(|a| {
                a.adapters
                    .scope
                    .replace(Some((format!("command:{name}"), true)));
                a.adapters.uses.borrow().len()
            });
            let out = body::translate_worker(&c, h, Vec::new(), injected);
            if let (Some(a), Some(n)) = (c.app, calls_before) {
                a.adapters.scope.replace(None);
                if !(out.body.is_ok() && gaps.is_empty()) {
                    a.adapters.uses.borrow_mut().truncate(n);
                }
            }
            counts = out.counts;
            match out.body {
                Ok(s) if gaps.is_empty() => {
                    statements = Some(s);
                    runtime_gaps = out.runtime_gaps;
                }
                Ok(_) => {}
                Err(g) => gaps.extend(g),
            }
        }
        None => gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "command without handle()".to_owned(),
            location: Some(file.to_owned()),
            evidence: String::new(),
            bridge: None,
        }),
    }
    let status = if statements.is_some() && runtime_gaps.is_empty() {
        Status::Generated
    } else {
        Status::Partial
    };
    let mut unit = Unit::new(Kind::Command, format!("command:{name}"), status)
        .file(format!("src/console/{module}.rs"))
        .source(Some(format!("{file}:{}", class.line)))
        .detail("php", &class.fqn);
    if statements.is_none() {
        unit = unit.reason("the command fails until its body is translated");
        unit.gaps = gaps.clone();
    } else if !runtime_gaps.is_empty() {
        unit = unit.reason(
            "The analysis covers the full body. The listed gaps identify unsupported execution paths.",
        );
        unit.gaps = runtime_gaps.clone();
    }
    Some((
        ir::Command {
            function: module.to_owned(),
            module: module.to_owned(),
            php_class: class.fqn.clone(),
            source: format!("{file}:{}", class.line),
            name,
            description,
            args,
            body: statements,
            gaps,
            runtime_gaps,
        },
        unit,
        counts,
    ))
}

/// `app:import {file} {--force} {--limit=} {--mode=fast : The mode}`.
pub fn parse_signature(sig: &str) -> (String, Vec<ir::CommandArg>) {
    let name = sig.split_whitespace().next().unwrap_or("").to_owned();
    let mut args = Vec::new();
    let mut rest = sig;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        let inner = rest[open + 1..open + close].trim();
        rest = &rest[open + close + 1..];
        let (spec, doc) = match inner.split_once(" : ") {
            Some((s, d)) => (s.trim(), Some(d.trim().to_owned())),
            None => (inner, None),
        };
        if let Some(opt) = spec.strip_prefix("--") {
            let opt = opt.split('|').next_back().unwrap_or(opt);
            match opt.split_once('=') {
                Some((n, "")) => args.push(ir::CommandArg {
                    php: n.to_owned(),
                    name: names::ident(n),
                    kind: ir::ArgKind::Value,
                    default: None,
                    doc,
                }),
                Some((n, d)) => args.push(ir::CommandArg {
                    php: n.to_owned(),
                    name: names::ident(n),
                    kind: ir::ArgKind::ValueWithDefault,
                    default: Some(d.to_owned()),
                    doc,
                }),
                None => args.push(ir::CommandArg {
                    php: opt.to_owned(),
                    name: names::ident(opt),
                    kind: ir::ArgKind::Flag,
                    default: None,
                    doc,
                }),
            }
        } else if let Some(n) = spec.strip_suffix('?') {
            args.push(ir::CommandArg {
                php: n.to_owned(),
                name: names::ident(n),
                kind: ir::ArgKind::OptionalPositional,
                default: None,
                doc,
            });
        } else {
            args.push(ir::CommandArg {
                php: spec.to_owned(),
                name: names::ident(spec),
                kind: ir::ArgKind::Positional,
                default: None,
                doc,
            });
        }
    }
    (name, args)
}

/// The gap of a policy method's argument that has no generated type.
pub(crate) const NOT_A_MODEL: &str = "policy argument that isn't a model";

#[allow(clippy::too_many_arguments)]
fn policy(
    class: &php::Class,
    file: &str,
    module: &str,
    structs: &BTreeMap<String, String>,
    ctx: &MakeCtx<'_, '_>,
    coverage: &mut Coverage,
    attrs: Vec<Gap>,
    app: Option<&body::AppCtx<'_>>,
) -> (ir::Policy, Unit) {
    let name = names::type_name(names::basename(&class.fqn));
    let mut methods = Vec::new();
    let mut all_gaps = attrs.clone();
    // The policy's own counts: what its abilities add to the coverage.
    let before = coverage.clone();
    for m in &class.methods {
        if m.is_static || m.name.starts_with("__") || m.name == "before" {
            continue;
        }
        // The class's attribute gaps deny every ability; the unit names them once.
        let mut gaps = attrs.clone();
        let mut params = Vec::new();
        let mut vars = Vec::new();
        for p in &m.params {
            match p.hint.as_deref().and_then(|h| structs.get(h)) {
                Some(s) => {
                    let ty = if p.nullable {
                        format!("Option<&{s}>")
                    } else {
                        format!("&{s}")
                    };
                    params.push((names::ident(&p.name), ty));
                    vars.push((p.name.clone(), Ty::Model(s.clone())));
                    if p.nullable {
                        gaps.push(Gap {
                            class: GapClass::NotYet,
                            construct: "policy method for guests (nullable user)".to_owned(),
                            location: Some(format!("{file}:{}", m.line)),
                            evidence: format!("`?{} ${}`", p.hint.as_deref().unwrap_or(""), p.name),
                            bridge: None,
                        });
                    }
                }
                None => gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: NOT_A_MODEL.to_owned(),
                    location: Some(format!("{file}:{}", m.line)),
                    evidence: format!("`{} ${}`", p.hint.as_deref().unwrap_or("untyped"), p.name),
                    bridge: None,
                }),
            }
        }
        let c = ctx(Mode::Policy, BTreeMap::new());
        let translated = body::translate_policy(&c, m, vars, app);
        let counts = translated.counts;
        coverage.methods_total += 1;
        coverage.expressions_total += counts.expressions;
        let mut statements = None;
        let mut asynchronous = false;
        match translated.body {
            Ok(s) if gaps.is_empty() => {
                // An ability that isn't translated in full denies: nothing of its body runs.
                coverage.expressions_translated += counts.translated;
                coverage.methods_translated += 1;
                // laravel-rust-http-macros src/policy.rs accepts async abilities.
                asynchronous = needs_await(&s);
                gaps.extend(translated.runtime_gaps);
                statements = Some(s);
            }
            Ok(_) => {}
            Err(g) => gaps.extend(g),
        }
        all_gaps.extend(gaps.iter().skip(attrs.len()).cloned());
        methods.push(ir::PolicyMethod {
            name: names::ident(&m.name),
            php: m.name.clone(),
            line: m.line,
            params,
            body: statements,
            asynchronous,
            gaps,
        });
    }
    let status = if all_gaps.is_empty() {
        Status::Generated
    } else {
        Status::Partial
    };
    let mut unit = crate::report::counts(
        Unit::new(Kind::Policy, format!("policy:{}", class.fqn), status)
            .file(format!("src/policies/{module}.rs"))
            .source(Some(format!("{file}:{}", class.line))),
        coverage.methods_total - before.methods_total,
        coverage.methods_translated - before.methods_translated,
        coverage.expressions_total - before.expressions_total,
        coverage.expressions_translated - before.expressions_translated,
    );
    if methods
        .iter()
        .any(|m| m.body.is_some() && !m.gaps.is_empty())
    {
        unit = unit.reason(
            "checked abilities propagate a 501 on unsupported storage; untranslated abilities deny",
        );
    } else if !all_gaps.is_empty() {
        unit = unit.reason("abilities whose body isn't translated deny");
    }
    unit.gaps = all_gaps;
    (
        ir::Policy {
            name,
            module: module.to_owned(),
            php_class: class.fqn.clone(),
            source: format!("{file}:{}", class.line),
            methods,
        },
        unit,
    )
}

/// Whether translated statements run a query (the ability is then `async`).
fn needs_await(stmts: &[S]) -> bool {
    let text = format!("{stmts:?}");
    ["Find", "FindOrFail", "Query", "All", "Load", "Bind"]
        .iter()
        .any(|k| text.contains(&format!("{k} {{")))
}
