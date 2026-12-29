//! Handler bodies (`body::S`, `body::E`) as Go: a generated handler is
//! `func(r *web.Request, params []string) *web.Response`. Go has no expression blocks, so a
//! fallible step (a query, a binding) is lifted into the statements before the one that uses
//! it, in PHP's order, and its error ends the handler (`return web.Fail(err)`). A construct the
//! target can't render yet makes the whole handler fail closed (501, `php.NotTranslated()`),
//! with a `not_yet` gap per construct; nothing of it runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use cognate_gen::body::app::{
    self, AppE, AppQuery, AppS, ColTy, FIND_KEY, LoadPath, QEnd, ROW_ONLY, When,
};
use cognate_gen::body::http::{HttpE, HttpOpt};
use cognate_gen::body::lazy;
use cognate_gen::body::login::{LoginE, Via};
use cognate_gen::body::redirect::Flash;
use cognate_gen::body::upsert::{Cmp, UPSERTED, Upsert};
use cognate_gen::body::walk;
use cognate_gen::body::worker::{WorkerE, WorkerS};
use cognate_gen::body::{Absent, Body, E, HParam, InputRead, ObjTy, QueryEnd, S, ThisProp, Ty};
use cognate_gen::ir::{
    App, FieldType, Handler, HandlerModule, Job, MiddlewareStub, Model, RelationKind,
};
use cognate_gen::php::BinOp;
use cognate_gen::report::{Gap, GapClass};

use crate::golang::{self, local, pascal, quote};

pub(super) const OMITTED_CALL: &str = "a call of an app function the target doesn't render";
pub(super) const OMITTED_JOB: &str = "a queued job the target doesn't render";

/// Why a construct isn't rendered.
#[derive(Debug, Clone)]
pub(super) struct Unsupported {
    pub construct: String,
    pub evidence: String,
    /// It needs the services layer (pending Cognate R2).
    pub services: bool,
    /// With `--all-gaps`: the gaps of the body's later statements, which the report lists too.
    /// The code is the same either way: the body fails closed at its first gap.
    pub also: Vec<Unsupported>,
}

impl Unsupported {
    /// This gap and the body's later ones (`also`, and theirs: a closure's own later gaps), in
    /// order.
    pub fn all(&self) -> Vec<Unsupported> {
        let mut out = vec![Unsupported {
            also: Vec::new(),
            ..self.clone()
        }];
        for a in &self.also {
            out.extend(a.all());
        }
        out
    }
}

type R<T> = Result<T, Unsupported>;

fn unsupported<T>(construct: impl Into<String>, evidence: impl Into<String>) -> R<T> {
    Err(Unsupported {
        construct: construct.into(),
        evidence: evidence.into(),
        services: false,
        also: Vec::new(),
    })
}

/// What a module of handlers needs from the rest of the target.
pub(super) struct Ctx<'a> {
    pub app: &'a App,
    /// Views the target converted, by name (`notes.show`).
    pub views: &'a BTreeSet<String>,
    /// Inputs the target rendered, by struct name.
    pub inputs: &'a BTreeSet<String>,
    /// The app's own functions the target renders (`app_fns`), by their Rust name.
    pub functions: &'a BTreeMap<String, FnSig>,
    /// The queued jobs the target renders (`ir::Job::name`).
    pub jobs: &'a BTreeSet<String>,
    /// `--all-gaps`: a body goes on past a statement it can't render, so the report lists every
    /// statement's gap, not only the first (the code still fails closed at the first).
    pub all_gaps: bool,
}

/// An app function's Go side: its name and what it returns (`Ty::Null`: nothing).
#[derive(Debug, Clone)]
pub(super) struct FnSig {
    pub go: String,
    pub ret: Ty,
    /// It may start a tenant (`tenancy()->initialize()`, its own or a function's it calls),
    /// which PHP keeps for the rest of the request: it returns the request its caller goes on
    /// with first, `(*web.Request, T, error)`. Cognate's `AppFn::tenant` decides.
    pub tenant: bool,
}

/// What a body is rendered into: a handler (errors become responses), a translated middleware
/// (a handler that also has `next`) or an app function (errors are returned, with the zero
/// value of its result).
#[derive(Debug, Clone)]
enum Mode {
    Handler,
    Middleware,
    Function { zero: Option<String> },
}

/// One rendered handler: its Go function and, when it fails closed, why.
pub(super) struct Rendered {
    pub code: String,
    pub imports: BTreeSet<String>,
    pub tiny: Option<String>,
    /// Service and method of each package call in the emitted body.
    pub adapters: Vec<(String, String)>,
    pub failed: Vec<Unsupported>,
}

/// The Go function name of a handler (`note_controller`, `show` -> `NoteControllerShow`).
pub(super) fn function_name(module: &str, function: &str) -> String {
    format!("{}{}", pascal(module), pascal(function))
}

/// A handler as Go.
pub(super) fn handler(cx: &Ctx, m: &HandlerModule, h: &Handler) -> Rendered {
    let name = function_name(&m.module, &h.function);
    let mut doc = format!(
        "{name} is PHP's `{}`{}.\n\nRoutes: {}.\n",
        h.php,
        h.source
            .as_ref()
            .map(|s| format!(" ({s})"))
            .unwrap_or_default(),
        h.routes
            .iter()
            .map(|r| format!("`{r}`"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut imports = BTreeSet::new();
    imports.insert("go.laravel.com/web".to_owned());
    let sig = format!("func {name}(r *web.Request, params []string) *web.Response {{\n");
    let stub = |doc: &mut String, reasons: &[String], imports: &mut BTreeSet<String>| {
        for line in reasons {
            let _ = writeln!(doc, "- {line}");
        }
        doc.push_str("Until it is, the handler answers 501 Not Implemented (fails closed).\n");
        imports.insert("app/php".to_owned());
        format!(
            "{}{sig}\treturn php.NotTranslated()\n}}\n",
            golang::comment(doc, "")
        )
    };
    match &h.body {
        Body::Stub(stub_body) => {
            let _ = writeln!(
                doc,
                "\ncognate-go: body not translated by Cognate ({}).",
                stub_body.category
            );
            let reasons: Vec<String> = stub_body
                .gaps
                .iter()
                .take(12)
                .map(|g| {
                    format!(
                        "{}{}",
                        g.construct,
                        g.location
                            .as_ref()
                            .map(|l| format!(" at {l}"))
                            .unwrap_or_default()
                    )
                })
                .collect();
            Rendered {
                code: stub(&mut doc, &reasons, &mut imports),
                tiny: None,
                adapters: Vec::new(),
                imports,
                failed: Vec::new(),
            }
        }
        Body::Translated(t) => {
            let mut b = Gen::new(cx);
            b.all_gaps = cx.all_gaps;
            let result = b.translated(t);
            match b.with_passed(result) {
                Ok(body) => {
                    match &t.cut {
                        None => doc.push_str(
                            "\ncognate-go: translated by rules; accepted once it passes `cargo cognate diff`.\n",
                        ),
                        Some(cut) => {
                            let _ = writeln!(
                                doc,
                                "\ncognate-go: guard prefix. Translated up to `{}` (its first {}); from there it answers\n501 (fails closed): nothing before it writes.",
                                cut.location, cut.reason
                            );
                        }
                    }
                    let guard = b.input_guard();
                    imports.extend(b.imports);
                    let body = if b.session {
                        session_scope(&body)
                    } else {
                        body
                    };
                    let mut ready = queue_ready(cx, &t.stmts, Some(&t.runtime_gaps));
                    if !ready.is_empty()
                        && cognate_gen::queue_sites::checks_before_middleware(cx.app, h)
                    {
                        let check = ready.trim_end().replace('\n', "\n\t");
                        ready = format!(
                            "\tif !php.QueueChecked(r, {}) {{\n\t{check}\n\t}}\n",
                            quote(&h.php)
                        );
                    }
                    if !ready.is_empty() {
                        imports.insert("app/php".to_owned());
                    }
                    let body = format!("{guard}{ready}{body}");
                    Rendered {
                        code: format!("{}{sig}{body}}}\n", golang::comment(&doc, "")),
                        tiny: b.tiny,
                        adapters: b.adapters,
                        imports,
                        failed: Vec::new(),
                    }
                }
                Err(e) => {
                    doc.push_str(
                        "\ncognate-go: the Laravel Go target can't render this body yet:\n",
                    );
                    let reasons = vec![if e.services {
                        format!("{} ({})", crate::notes::SERVICES_GAP, e.construct)
                    } else if e.evidence.is_empty() {
                        e.construct.clone()
                    } else {
                        format!("{}: {}", e.construct, e.evidence)
                    }];
                    Rendered {
                        code: stub(&mut doc, &reasons, &mut imports),
                        tiny: None,
                        adapters: Vec::new(),
                        imports,
                        failed: e.all(),
                    }
                }
            }
        }
    }
}

/// A handler body that writes the PHP app's session, run in a closure: its response, an error
/// one too, goes through `bridgeapp.SessionWrites.Finish`, which sends the queued writes.
fn session_scope(body: &str) -> String {
    let mut inner = String::new();
    for l in body.lines() {
        if !l.is_empty() {
            inner.push('\t');
            inner.push_str(l);
        }
        inner.push('\n');
    }
    format!(
        "\tcognate_goSession := &bridgeapp.SessionWrites{{}}\n\n\treturn cognate_goSession.Finish(r, func() *web.Response {{\n{inner}\t}}())\n"
    )
}

/// The zero value of a Go type, for a function's early returns.
fn zero_of(go: &str) -> String {
    match go {
        "string" => "\"\"".to_owned(),
        "int64" | "float64" => "0".to_owned(),
        "bool" => "false".to_owned(),
        "time.Time" => "time.Time{}".to_owned(),
        t if t.starts_with('*') || t.starts_with("[]") || t == "any" => "nil".to_owned(),
        t => format!("{t}{{}}"),
    }
}

/// One of the app's own methods (`ir::App.app_fns`, `src/app_code.rs` in the Rust target) as a
/// Go function `App<Name>(r *web.Request, params...) (T, error)`.
pub(super) fn app_function(
    cx: &Ctx,
    f: &cognate_gen::body::AppFn,
) -> Result<Rendered, Unsupported> {
    let Some(sig) = cx.functions.get(&f.rust) else {
        return unsupported("an app function the target doesn't render", f.rust.clone());
    };
    if !runtime_gaps_rendered(&f.runtime_gaps) || !runtime_gaps_rendered(&f.tx_runtime_gaps) {
        return unsupported(
            "an app function that fails closed on some paths (runtime gaps)",
            f.key.clone(),
        );
    }
    let Ok(stmts) = &f.body else {
        return unsupported("an app function Cognate doesn't translate", f.key.clone());
    };
    let mut g = Gen::new(cx);
    g.fn_top = true;
    g.fn_response = sig.ret == Ty::Response;
    g.ret_req = sig.tenant;
    let mut params = vec!["r *web.Request".to_owned()];
    for p in f.params.iter().filter(|p| !p.request) {
        let go = g.typ(&p.ty)?;
        if p.by_ref {
            // A model the function writes (`FnParam.by_ref`) is the caller's, as PHP passes the
            // object: a pointer, read and written through as `(*name)`.
            if !matches!(p.ty, Ty::Model(_)) {
                return unsupported(
                    "a value of this type that a function writes",
                    format!("{}: {:?}", f.key, p.ty),
                );
            }
            let name = local(&p.name);
            params.push(format!("{name} *{go}"));
            g.narrow(&p.name, p.ty.clone(), format!("(*{name})"));
            continue;
        }
        params.push(format!("{} {go}", local(&p.name)));
        g.declare(&p.name, p.ty.clone());
    }
    let (ret, zero) = match (sig.ret == Ty::Null, sig.tenant) {
        (true, false) => ("error".to_owned(), None),
        (true, true) => ("(*web.Request, error)".to_owned(), None),
        (false, tenant) => {
            let go = g.typ(&sig.ret)?;
            let zero = zero_for(&sig.ret, &go);
            if tenant {
                (format!("(*web.Request, {go}, error)"), Some(zero))
            } else {
                (format!("({go}, error)"), Some(zero))
            }
        }
    };
    g.mode = Mode::Function { zero: zero.clone() };
    g.all_gaps = cx.all_gaps;
    let body = g.stmts(stmts);
    g.all_gaps = false;
    g.with_passed(body)?;
    // Cognate's `AppFn::tenant` decides whether the function returns the request; the body
    // rendered here must agree (it started a tenant, or called a function that may).
    if g.tenant != sig.tenant {
        return unsupported(
            "an app function whose tenant the Go target and Cognate's AppFn::tenant see differently",
            f.key.clone(),
        );
    }
    if !terminates(stmts) {
        let line = match &zero {
            None => g.ret("nil"),
            Some(z) => g.ret(&format!("{z}, nil")),
        };
        g.line(&line);
    }
    let mut imports = std::mem::take(&mut g.imports);
    imports.insert("go.laravel.com/web".to_owned());
    if zero.as_deref() == Some("time.Time{}") {
        imports.insert("time".to_owned());
    }
    let mut doc = format!(
        "{} is PHP's `{}` ({}), one of the app's own methods its handlers call.\n",
        sig.go, f.key, f.source
    );
    if sig.tenant {
        doc.push_str(
            "\nIt may start a tenant (`tenancy()->initialize()`), which PHP keeps for the rest of the\nrequest: it returns the request its caller goes on with.\n",
        );
    }
    let code = format!(
        "{}func {}({}) {ret} {{\n{}{}}}\n",
        golang::comment(&doc, ""),
        sig.go,
        params.join(", "),
        g.input_guard(),
        g.out
    );
    Ok(Rendered {
        code,
        imports,
        tiny: g.tiny,
        adapters: g.adapters,
        failed: Vec::new(),
    })
}

/// The Go name a route uses for a translated middleware (`set_locale` -> `MiddlewareSetLocale`):
/// a `web.Middleware`, or for one with parameters a function of the route's text.
pub(super) fn middleware_name(m: &MiddlewareStub) -> String {
    format!("Middleware{}", pascal(&m.module))
}

/// A translated middleware (`MiddlewareStub.body`, `handle()` in full) as Go: it marks the
/// request as having gone through the PHP class (`php.Passed`, for an input whose authorization
/// rests on it), then runs the body; `$next($request)` is `next(r)`. One with parameters
/// (`handle($request, $next, string $role, string $mode = 'strict')`) binds the route's text
/// (`Class:admin`) by position: a missing one takes its PHP default, and without one PHP's
/// ArgumentCountError is a 500; text past the last parameter is ignored, as PHP ignores extra
/// arguments.
pub(super) fn middleware(
    cx: &Ctx,
    m: &MiddlewareStub,
    stmts: &[S],
) -> Result<Rendered, Unsupported> {
    let name = middleware_name(m);
    let inner = format!("middleware{}", pascal(&m.module));
    let mut g = Gen::new(cx);
    g.mode = Mode::Middleware;
    g.uses("app/php");
    g.uses("go.laravel.com/web");
    g.line(&format!("r = php.MarkPassed(r, {})", quote(&m.php_class)));
    for (i, (param, default)) in m.params.iter().enumerate() {
        let v = local(param);
        match default {
            Some(d) => g.line(&format!("{v} := php.Arg(params, {i}, {})", quote(d))),
            None => {
                g.line(&format!("if len(params) <= {i} {{"));
                g.depth += 1;
                g.line(&format!(
                    "return web.Fail(php.HTTP(500, {}))",
                    quote(&format!(
                        "Too few arguments to function {}::handle(): the route gives no `${param}`",
                        m.php_class
                    ))
                ));
                g.depth -= 1;
                g.line("}");
                g.line(&format!("{v} := params[{i}]"));
            }
        }
        g.line(&format!("_ = {v}"));
        g.declare(param, Ty::Str);
    }
    g.all_gaps = cx.all_gaps;
    let body = g.stmts(stmts);
    g.all_gaps = false;
    g.with_passed(body)?;
    if !terminates(stmts) {
        return unsupported(
            "a middleware body that doesn't end in `$next` or a response",
            m.php_class.clone(),
        );
    }
    let guard = format!("{}{}", g.input_guard(), queue_ready(cx, stmts, None));
    let mut doc = format!(
        "{name} is the PHP middleware `{}`{}, translated.\n",
        m.php_class,
        m.source
            .as_ref()
            .map(|s| format!(" ({s})"))
            .unwrap_or_default()
    );
    let code = if m.params.is_empty() {
        format!(
            "{}var {name} web.Middleware = web.MiddlewareFunc({inner})\n\nfunc {inner}(r *web.Request, next web.Next) *web.Response {{\n{guard}{}}}\n",
            golang::comment(&doc, ""),
            g.out
        )
    } else {
        let list: Vec<String> = m
            .params
            .iter()
            .map(|(p, d)| match d {
                Some(d) => format!("${p} = {}", quote(d)),
                None => format!("${p}"),
            })
            .collect();
        let _ = write!(
            doc,
            "\nIts parameters, from the route's text (`{}:a,b`): {}.\n",
            m.php_class.rsplit('\\').next().unwrap_or(&m.php_class),
            list.join(", ")
        );
        format!(
            "{}func {name}(params ...string) web.Middleware {{\n\treturn web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {{\n\t\treturn {inner}(r, next, params)\n\t}})\n}}\n\nfunc {inner}(r *web.Request, next web.Next, params []string) *web.Response {{\n{guard}{}}}\n",
            golang::comment(&doc, ""),
            g.out
        )
    };
    Ok(Rendered {
        code,
        imports: g.imports,
        tiny: g.tiny,
        adapters: g.adapters,
        failed: Vec::new(),
    })
}

/// The gap a construct the target can't render gives its unit.
pub(super) fn gap_of(u: &Unsupported, location: Option<String>) -> Gap {
    Gap {
        class: GapClass::NotYet,
        construct: if u.services {
            crate::notes::SERVICES_GAP.to_owned()
        } else {
            format!("{}: {}", super::laravel_go::TARGET_ID, u.construct)
        },
        location,
        evidence: if u.services {
            format!(
                "The Go target cannot translate `{}` in this form.",
                u.construct
            )
        } else {
            u.evidence.clone()
        },
        bridge: None,
    }
}

#[test]
fn a_service_gap_and_its_review_describe_the_target_limitation() {
    let issue = Unsupported {
        construct: "call".to_owned(),
        evidence: String::new(),
        services: true,
        also: Vec::new(),
    };
    let gap = gap_of(&issue, None);
    assert_eq!(gap.construct, crate::notes::SERVICES_GAP);
    assert_eq!(
        gap.evidence,
        "The Go target cannot translate `call` in this form."
    );

    let recorder = crate::notes::Recorder::default();
    recorder.gap("handler", gap);
    recorder.services("handler", &issue.construct, None);
    let notes = recorder.take();
    let gaps = &notes.gaps["handler"];
    assert_eq!(gaps.len(), 2);
    assert_eq!(
        gaps[1].evidence,
        "The Go target needs a structured representation of `call` to translate it."
    );
    assert_eq!(notes.review.len(), 1);
    assert_eq!(
        notes.review[0].why,
        "The Go target cannot translate this use of application services from the available representation."
    );
}

/// The Go type of a body type.
pub(super) fn go_type(t: &Ty) -> R<String> {
    Ok(match t {
        Ty::Str => "string".to_owned(),
        Ty::Int => "int64".to_owned(),
        Ty::Float => "float64".to_owned(),
        Ty::Bool => "bool".to_owned(),
        Ty::Json | Ty::Null => "any".to_owned(),
        Ty::Model(m) => format!("models.{m}"),
        Ty::OptModel(m) => format!("*models.{m}"),
        Ty::Models(m) => format!("[]models.{m}"),
        Ty::KeyedModels(m) => format!("[]php.Keyed[models.{m}]"),
        Ty::Record(fqn) => record_name(fqn),
        // A nullable object of the services is the object's own pointer or interface, nil for
        // null, as the services hold it (`services::go_ty_in`).
        Ty::Opt(inner) if is_handle(inner) => go_type(inner)?,
        Ty::Opt(inner) => format!("*{}", go_type(inner)?),
        Ty::Time => "time.Time".to_owned(),
        Ty::Input(i) => format!("inputs.{i}"),
        Ty::Response => "*web.Response".to_owned(),
        Ty::PhpUser => "bridgeapp.GuardUser".to_owned(),
        Ty::Exc(_) => "*php.Exception".to_owned(),
        Ty::Obj(_, ObjTy::HttpResponse) => "*php.HTTPResponse".to_owned(),
        Ty::Obj(_, cognate_gen::body::ObjTy::Service(c)) => {
            super::services::go_ty_in(&cognate_gen::php_ir::Ty::Obj(c.clone()), "services.")
                .map_err(|why| Unsupported {
                    construct: "an object of this kind".to_owned(),
                    evidence: why,
                    services: false,
                    also: Vec::new(),
                })?
        }
        other => return unsupported("a value of this type", format!("{other:?}")),
    })
}

/// The Go struct of a record (Cognate's `RecordDef`: a value class of the app that holds models).
fn record_name(fqn: &str) -> String {
    use cognate_gen::names;
    format!("{}_CognateRecord", names::type_name(names::basename(fqn)))
}

/// The record of PHP class `fqn`, when `handlers/records.go` has its struct.
fn record<'a>(app: &'a App, fqn: &str) -> R<&'a cognate_gen::body::app::RecordDef> {
    let name = record_name(fqn);
    let mut named = app.records.iter().filter(|d| record_name(&d.fqn) == name);
    let (Some(def), None) = (named.next(), named.next()) else {
        return unsupported("a value class whose name another one has", fqn.to_owned());
    };
    for f in &def.fields {
        // A record in a record would need its own check, a struct holding itself a pointer.
        if holds_record(&f.ty) {
            return unsupported(
                "a value class that holds another one",
                format!("{fqn}::${}", f.php),
            );
        }
        go_type(&f.ty)?;
    }
    Ok(def)
}

fn holds_record(t: &Ty) -> bool {
    match t {
        Ty::Record(_) => true,
        Ty::Opt(inner) => holds_record(inner),
        _ => false,
    }
}

/// `handlers/records.go`: the structs of the records the target renders; none, no file.
pub(super) fn records_file(header: &str, app: &App) -> Option<String> {
    let cx = Ctx {
        app,
        views: &BTreeSet::new(),
        inputs: &BTreeSet::new(),
        functions: &BTreeMap::new(),
        jobs: &BTreeSet::new(),
        all_gaps: false,
    };
    let mut g = Gen::new(&cx);
    let mut out = String::new();
    for def in &app.records {
        if record(app, &def.fqn).is_err() {
            continue;
        }
        let mut fields = Vec::new();
        for f in &def.fields {
            fields.push((pascal(&f.rust), g.typ(&f.ty).ok()?));
        }
        let width = fields.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
        let name = record_name(&def.fqn);
        let _ = write!(
            out,
            "\n{}type {name} struct {{\n",
            golang::comment(
                &format!("{name} is PHP's `{}`, a value object.", def.fqn),
                ""
            )
        );
        for (field, go) in fields {
            let _ = writeln!(out, "\t{field:width$} {go}");
        }
        out.push_str("}\n");
    }
    (!out.is_empty()).then(|| {
        format!(
            "{header}\n// The app's value objects that hold models (Cognate's records).\n\npackage handlers\n\n{}{out}",
            golang::imports(&g.imports)
        )
    })
}

/// `config()`'s key of the connection stancl/tenancy's own models use.
const CENTRAL_KEY: &str = "tenancy.database.central_connection";

/// The gap of a call of a function that may start a tenant where the code after it can't go on
/// in the tenant (the app-fn-tenant fix's construct, for the same shapes).
const TENANT_CALL: &str =
    "a call of a method that starts a tenant, where the code after it can't go on in the tenant";

/// Whether a body value of type `t` is an object of the services held by a pointer or an
/// interface (a class's or an interface's object, not an enum's case): its nullable form is the
/// same Go value, nil for null.
fn is_handle(t: &Ty) -> bool {
    use cognate_gen::php_ir::ClassKind;
    match t {
        Ty::Obj(_, cognate_gen::body::ObjTy::Service(c)) => {
            matches!(c.kind, ClassKind::Class | ClassKind::Interface)
        }
        _ => false,
    }
}

/// Whether PHP's truthiness of a value of type `t` is "it isn't null": an object of the services
/// (PHP's objects are always true) held by a pointer or an interface, or a nullable object.
fn truthy_is_not_nil(t: &Ty) -> bool {
    match t {
        Ty::Opt(inner) => matches!(
            **inner,
            Ty::Record(_) | Ty::Obj(_, cognate_gen::body::ObjTy::Service(_))
        ),
        other => is_handle(other),
    }
}

/// Whether `e` is a `?->` chain whose last step is a collection method on models or an array.
fn is_collection_chain(e: &E) -> bool {
    let E::App(e) = e else { return false };
    let AppE::OptChain { body, .. } = &**e else {
        return false;
    };
    matches!(&**body, E::App(step) if matches!(**step, AppE::ModelColl(_)))
}

/// The value the Go variable `ptr` of a nullable holds once it isn't null: `*ptr`, or the
/// variable itself for an object of the services (its own handle).
fn deref(ptr: &str, inner: &Ty) -> String {
    if is_handle(inner) {
        ptr.to_owned()
    } else {
        format!("*{ptr}")
    }
}

/// The zero value of the Go type `go` of a body type, for a function's early returns: an
/// interface's object is nil, an enum's case its type's zero.
fn zero_for(ty: &Ty, go: &str) -> String {
    use cognate_gen::php_ir::ClassKind;
    match ty {
        Ty::Obj(_, cognate_gen::body::ObjTy::Service(c)) if c.kind == ClassKind::Interface => {
            "nil".to_owned()
        }
        Ty::Obj(_, cognate_gen::body::ObjTy::Service(c)) if c.kind == ClassKind::Enum => {
            format!("{go}(0)")
        }
        _ => zero_of(go),
    }
}

/// The Go field of a model's field (the key is always `ID`, Laravel Go's rule).
pub(super) fn model_field(model: &Model, rust_field: &str) -> String {
    match model.fields.iter().find(|f| f.name == rust_field) {
        Some(f) if f.key || (f.name == "id" && !model.fields.iter().any(|col| col.key)) => {
            "ID".to_owned()
        }
        _ => {
            let p = pascal(rust_field);
            if p == "ID" { "Id".to_owned() } else { p }
        }
    }
}

/// The column of a model's field.
pub(super) fn model_column(model: &Model, rust_field: &str) -> String {
    model
        .fields
        .iter()
        .find(|f| f.name == rust_field)
        .map(|f| f.column.clone().unwrap_or_else(|| f.name.clone()))
        .unwrap_or_else(|| rust_field.to_owned())
}

/// A function body being rendered.
struct Gen<'a, 'c> {
    cx: &'a Ctx<'c>,
    out: String,
    depth: usize,
    /// The expression runs before the app's first write, for its 501 alone.
    only_stops: bool,
    /// The variable of the request a write went to the central database from: its observers run on
    /// that one's connection (`php.InCurrent`).
    current: Option<String>,
    /// The variable outside the closure of a write on the central database that says whether an
    /// upsert in it created its row.
    made: Option<String>,
    tmp: usize,
    scopes: Vec<BTreeMap<String, Ty>>,
    /// The Go name of a variable narrowed under another one (`let Some(x) = x`: Go can't
    /// redeclare `x` with another type in the same block), one map per scope.
    aliases: Vec<BTreeMap<String, String>>,
    imports: BTreeSet<String>,
    mode: Mode,
    /// An app function's own body, or a tenant's `run()` callback (not another closure):
    /// `tenancy()->initialize()` goes on in it.
    fn_top: bool,
    /// The app function returns a response: `return <response>` in it is its value.
    fn_response: bool,
    /// The app function returns the request first (`FnSig::tenant`).
    ret_req: bool,
    /// The body started a tenant or called a function that may (`FnSig::tenant`).
    tenant: bool,
    /// Rendering the rest of the body's own `tenancy()->initialize()`.
    after_init: bool,
    /// The body writes the PHP app's session (`S::SessionWrite`): the handler queues the
    /// writes on `cognate_goSession` and sends them with its response.
    session: bool,
    /// `--all-gaps`, in a handler's, middleware's or app function's own body and in the
    /// closures rendered in it (`sub`): a statement it can't render is passed, its gap kept.
    all_gaps: bool,
    /// The gaps of the statements it went past (`all_gaps`).
    passed: Vec<Unsupported>,
    /// `AppS::Snapshot`: a model variable's attribute before its first change (Eloquent's
    /// `original`), by (variable, field): the Go variable that holds it, for `save()`.
    snapshots: BTreeMap<(String, String), String>,
    /// The body reads the request's input by key (`php.InputText`, `php.InputOpt`): it answers
    /// 501 first for an input not read here (`input_guard`).
    reads_input: bool,
    /// The body reads uploaded files by their keys, which `input_guard` lets through.
    uploads: bool,
    /// A read that may encounter unsupported SQLite storage at runtime.
    tiny: Option<String>,
    adapters: Vec<(String, String)>,
    /// The job whose `handle()` or `failed()` this is, for `$this->x`.
    job: Option<&'a Job>,
    /// The loops of the body's own statements around this one, innermost last: how many scopes
    /// were open where each began. A closure's statements are in none (`sub`).
    loops: Vec<usize>,
}

impl<'a, 'c> Gen<'a, 'c> {
    fn new(cx: &'a Ctx<'c>) -> Self {
        Self {
            cx,
            out: String::new(),
            depth: 1,
            only_stops: false,
            current: None,
            made: None,
            tmp: 0,
            scopes: vec![BTreeMap::new()],
            aliases: vec![BTreeMap::new()],
            imports: BTreeSet::new(),
            mode: Mode::Handler,
            fn_top: false,
            fn_response: false,
            ret_req: false,
            tenant: false,
            after_init: false,
            session: false,
            all_gaps: false,
            passed: Vec::new(),
            snapshots: BTreeMap::new(),
            reads_input: false,
            uploads: false,
            tiny: None,
            adapters: Vec::new(),
            job: None,
            loops: Vec::new(),
        }
    }

    /// The lines a body that reads the request's input by key starts with: PHP's input() of a
    /// request whose input isn't read here (`php.InputNotHere`: a shape PHP reads by its version
    /// or the app's Laravel major) answers 501 before anything runs. None for another body.
    fn input_guard(&self) -> String {
        if !self.reads_input {
            return String::new();
        }
        let fail = match &self.mode {
            Mode::Handler | Mode::Middleware => {
                "return web.Fail(php.NotTranslatedHere(why))".to_owned()
            }
            Mode::Function { zero: None } => self.ret("php.NotTranslatedHere(why)"),
            Mode::Function { zero: Some(z) } => {
                self.ret(&format!("{z}, php.NotTranslatedHere(why)"))
            }
        };
        let asks = if self.uploads {
            "FormNotHere"
        } else {
            "InputNotHere"
        };
        format!("\tif why := php.{asks}(r); why != \"\" {{\n\t\t{fail}\n\t}}\n")
    }

    /// A body's result with the gaps of the statements it went past (`all_gaps`): the first gap
    /// is the error, the later ones its `also`. Without them, the result as it is.
    fn with_passed<T>(&mut self, r: R<T>) -> R<T> {
        let passed = std::mem::take(&mut self.passed);
        if passed.is_empty() {
            return r;
        }
        // A closure's statement can carry its body's later gaps (`also`): one flat list.
        let mut gaps: Vec<Unsupported> = passed.iter().flat_map(Unsupported::all).collect();
        if let Err(e) = r {
            gaps.extend(e.all());
        }
        let mut first = gaps.remove(0);
        first.also = gaps;
        Err(first)
    }

    /// Why a call of a function that may start a tenant isn't rendered here (the app-fn-tenant fix's rule,
    /// so both targets fail closed in the same places): only a statement of a handler's or a
    /// function's own block (not a nested block, a closure, a `try`, the rest of the body's own
    /// `tenancy()->initialize()` or a middleware) carries the tenant to the code after it.
    fn tenant_call_refused(&self) -> Option<&'static str> {
        if matches!(self.mode, Mode::Middleware) {
            return Some("in a middleware");
        }
        if self.depth != 1 {
            return Some("inside a block, a closure, a `try` or a larger expression");
        }
        if self.after_init {
            return Some("after the body's own `tenancy()->initialize()`");
        }
        None
    }

    /// Whether `s` has a call of a function that may start a tenant (`AppE::Call::tenant`) as
    /// its whole value (`$x = $this->m(..);`, `$this->m(..);`, `return $this->m(..);`), as
    /// Cognate's `body::tenant_call_shape`.
    fn tenant_call_stmt(s: &S) -> bool {
        let call =
            |e: &E| matches!(e, E::App(a) if matches!(&**a, AppE::Call { tenant: true, .. }));
        match s {
            S::Let { value, .. } | S::Assign { value, .. } | S::Expr(value) | S::Return(value) => {
                call(value)
            }
            S::App(a) => match &**a {
                AppS::Effect(e) | AppS::Return(e) | AppS::ReturnResponse(e) => call(e),
                _ => false,
            },
            _ => false,
        }
    }

    /// `return` of an app function's values: one that may start a tenant returns the request
    /// first (its caller goes on with it); a closure's are its own.
    fn ret(&self, values: &str) -> String {
        if self.ret_req {
            format!("return r, {values}")
        } else {
            format!("return {values}")
        }
    }

    /// The line that ends the body with an error: a handler fails, a function returns it.
    fn fail_line(&mut self, err: &str) {
        let line = match &self.mode {
            Mode::Handler | Mode::Middleware => format!("return web.Fail({err})"),
            Mode::Function { zero: None } => self.ret(err),
            Mode::Function { zero: Some(z) } => self.ret(&format!("{z}, {err}")),
        };
        self.line(&line);
    }

    /// Whether the body answers with a response (a handler or a middleware), not a value.
    fn responds(&self) -> bool {
        matches!(self.mode, Mode::Handler | Mode::Middleware)
    }

    /// A body rendered on its own (a closure's), with this one's variables in scope. With
    /// `--all-gaps` it goes past a statement it can't render as its enclosing body does; the
    /// closure's statement then fails with every gap of the closure (`with_passed`).
    fn sub(&self, mode: Mode) -> Gen<'a, 'c> {
        let mut g = Gen::new(self.cx);
        g.scopes = self.scopes.clone();
        g.aliases = self.aliases.clone();
        g.tmp = self.tmp;
        g.depth = self.depth + 1;
        g.mode = mode;
        g.all_gaps = self.all_gaps;
        g.snapshots = self.snapshots.clone();
        g.job = self.job;
        g.current.clone_from(&self.current);
        g.made.clone_from(&self.made);
        g
    }

    /// The environment variable a setting is read from.
    fn setting_variable(&self, key: &str) -> Option<&'a str> {
        let (_, value) = self.cx.app.php_config.iter().find(|(k, _)| k == key)?;
        match value {
            cognate_gen::ir::PhpConfigValue::Env { name, .. } => Some(name),
            _ => None,
        }
    }

    /// A query on the app's default (central) connection inside a tenant (`$connection =
    /// 'pgsql'`): a closure run with the central database (`php.OnCentral`), as Cognate's
    /// `using_connection` future; outside a tenant it is the default connection already.
    /// `setting`: the setting names the connection; where that is an environment variable's,
    /// `php.OnNamed` checks it first.
    fn central(&mut self, inner: &E, setting: Option<&str>) -> R<(String, Ty)> {
        let mut probe = self.sub(Mode::Function {
            zero: Some("nil".to_owned()),
        });
        let (_, ty) = probe.expr(inner)?;
        let go = self.typ(&ty)?;
        let mut sub = self.sub(Mode::Function {
            zero: Some(zero_for(&ty, &go)),
        });
        let (code, _) = sub.expr(inner)?;
        sub.line(&format!("return {}, nil", bare(code)));
        self.tmp = sub.tmp;
        self.imports.extend(std::mem::take(&mut sub.imports));
        self.adapters.append(&mut sub.adapters);
        if self.tiny.is_none() {
            self.tiny = sub.tiny.take();
        }
        self.reads_input |= sub.reads_input;
        self.uses("app/php");
        self.uses("go.laravel.com/web");
        let t = self.temp();
        let on = match setting.and_then(|key| self.setting_variable(key).map(|env| (key, env))) {
            Some((key, env)) => format!("php.OnNamed(r, {}, {}, ", quote(key), quote(env)),
            None => "php.OnCentral(r, ".to_owned(),
        };
        self.line(&format!(
            "{t}, err := {on}func(r *web.Request) ({go}, error) {{"
        ));
        self.out.push_str(&sub.out);
        self.line("})");
        self.line("if err != nil {");
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        Ok((t, ty))
    }

    /// `App::setLocale($x)`: the request's locale from here on (php.Localized's holder).
    fn set_locale(&mut self, e: &E) -> R<()> {
        let t = self.text(e)?;
        self.uses("app/php");
        self.line(&format!(
            "if err := php.SetLocale(r, {}); err != nil {{",
            bare(t)
        ));
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        Ok(())
    }

    /// `DB::transaction(fn () => ...)`: the callback's statements in a closure run inside a
    /// transaction on the request's connection (php.TransactionValue): its queries join it, an
    /// error rolls it back and ends the body; its value is bound to `bind`.
    fn transaction(
        &mut self,
        bind: Option<&str>,
        assign: bool,
        ret: &Ty,
        body: &[S],
        falls_through: bool,
    ) -> R<()> {
        let (go, zero) = if *ret == Ty::Null {
            (None, None)
        } else {
            let go = self.typ(ret)?;
            let zero = zero_for(ret, &go);
            (Some(go), Some(zero))
        };
        let mut sub = self.sub(Mode::Function { zero: zero.clone() });
        sub.uses("go.laravel.com/web");
        sub.line("r := r.WithContext(ctx)");
        sub.line("_ = r");
        let rendered = sub.stmts(body);
        sub.with_passed(rendered)?;
        if falls_through || !terminates(body) {
            match &zero {
                Some(z) => sub.line(&format!("return {z}, nil")),
                None => sub.line("return nil"),
            }
        }
        if sub.tenant {
            // The closure goes on with a request of its own (`r := r.WithContext(ctx)`): a
            // tenant started in it would end with it, where PHP keeps it.
            return unsupported(
                "a call that may start a tenant inside DB::transaction()",
                "",
            );
        }
        self.tmp = sub.tmp;
        self.imports.extend(std::mem::take(&mut sub.imports));
        self.adapters.append(&mut sub.adapters);
        if self.tiny.is_none() {
            self.tiny = sub.tiny.take();
        }
        self.reads_input |= sub.reads_input;
        self.uses("context");
        self.uses("app/php");
        match &go {
            None => {
                self.line("if err := php.Transaction(r, func(ctx context.Context) error {");
                self.out.push_str(&sub.out);
                self.line("}); err != nil {");
                self.depth += 1;
                self.fail_line("err");
                self.depth -= 1;
                self.line("}");
                if bind.is_some() {
                    return unsupported("a transaction's value that is nothing", "");
                }
            }
            Some(go) => {
                let t = self.temp();
                self.line(&format!(
                    "{t}, err := php.TransactionValue(r, func(ctx context.Context) ({go}, error) {{"
                ));
                self.out.push_str(&sub.out);
                self.line("})");
                self.line("if err != nil {");
                self.depth += 1;
                self.fail_line("err");
                self.depth -= 1;
                self.line("}");
                match bind {
                    Some(n) if assign => {
                        let v = self.go_name(n);
                        self.line(&format!("{v} = {t}"));
                    }
                    Some(n) => {
                        let v = local(n);
                        self.line(&format!("{v} := {t}"));
                        self.line(&format!("_ = {v}"));
                        self.declare(n, ret.clone());
                    }
                    None => self.line(&format!("_ = {t}")),
                }
            }
        }
        Ok(())
    }

    /// `tenancy()->central(fn)` (the callback on the central database, outside the tenant) or
    /// `$tenant->run(fn)` (in that tenant): the callback's statements in a closure that runs
    /// there, its value bound to `bind`.
    fn scoped(
        &mut self,
        scope: &E,
        bind: Option<&str>,
        assign: bool,
        ret: &Ty,
        body: &[S],
        falls_through: bool,
    ) -> R<()> {
        let mut central = false;
        let open = match scope {
            E::Console(c) if matches!(**c, cognate_gen::body::console::ConsoleE::Central) => {
                central = true;
                // An app on SQLite has no tenants here.
                if self.cx.app.driver == cognate_gen::ir::Driver::Sqlite {
                    self.uses("app/php");
                    "php.OnCentral(r, ".to_owned()
                } else {
                    self.uses("app/bridgeapp");
                    "bridgeapp.Central(r, ".to_owned()
                }
            }
            E::Console(_) => {
                return unsupported("a Cache::remember() callback", "");
            }
            tenant => {
                if self.cx.app.driver == cognate_gen::ir::Driver::Sqlite {
                    return unsupported("a tenant's run() on SQLite", "");
                }
                let (code, ty) = self.expr(tenant)?;
                let Ty::Model(m) = &ty else {
                    return unsupported(
                        "run() on a value that isn't a tenant model",
                        format!("{ty:?}"),
                    );
                };
                let key = match self
                    .model(m)?
                    .fields
                    .iter()
                    .find(|f| f.name == "id" || f.key)
                    .map(|f| f.ty.clone())
                {
                    Some(FieldType::Text | FieldType::Uuid) => format!("{}.ID", bare(code)),
                    Some(FieldType::I16 | FieldType::I32 | FieldType::I64) => {
                        self.uses("app/php");
                        format!("php.Str({}.ID)", bare(code))
                    }
                    other => {
                        return unsupported(
                            "a tenant whose key isn't text or an integer",
                            format!("{other:?}"),
                        );
                    }
                };
                self.uses("app/bridgeapp");
                format!("bridgeapp.RunIn(r, {key}, ")
            }
        };
        let (go, zero) = if *ret == Ty::Null {
            ("struct{}".to_owned(), "struct{}{}".to_owned())
        } else {
            let go = self.typ(ret)?;
            let zero = zero_for(ret, &go);
            (go, zero)
        };
        let mut sub = self.sub(Mode::Function {
            zero: Some(zero.clone()),
        });
        if !central {
            // A tenant's run() callback: a tenancy()->initialize() in it runs the rest of the
            // callback in that tenant, which ends with it (bridgeapp.RunIn), as stancl's run()
            // gives the one before it back.
            sub.fn_top = true;
            sub.fn_response = *ret == Ty::Response;
        }
        let rendered = sub.stmts(body);
        sub.with_passed(rendered)?;
        if falls_through || !terminates(body) {
            sub.line(&format!("return {zero}, nil"));
        }
        // A tenant started in the callback ends with it, as the callback's own request does:
        // run() gives the one before it back (or ends tenancy). central() only gives back one
        // that was there before, so a tenant it starts outside any would stay in PHP.
        if sub.tenant && central {
            return unsupported(
                "a call that may start a tenant inside tenancy()->central()",
                "",
            );
        }
        self.tmp = sub.tmp;
        self.imports.extend(std::mem::take(&mut sub.imports));
        self.adapters.append(&mut sub.adapters);
        if self.tiny.is_none() {
            self.tiny = sub.tiny.take();
        }
        self.reads_input |= sub.reads_input;
        self.uses("go.laravel.com/web");
        let t = self.temp();
        self.line(&format!(
            "{t}, err := {open}func(r *web.Request) ({go}, error) {{"
        ));
        self.out.push_str(&sub.out);
        self.line("})");
        self.line("if err != nil {");
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        match bind {
            _ if *ret == Ty::Null => self.line(&format!("_ = {t}")),
            Some(n) if assign => {
                let v = self.go_name(n);
                self.line(&format!("{v} = {t}"));
            }
            Some(n) => {
                let v = local(n);
                self.line(&format!("{v} := {t}"));
                self.line(&format!("_ = {v}"));
                self.declare(n, ret.clone());
            }
            None => self.line(&format!("_ = {t}")),
        }
        Ok(())
    }

    /// `try { .. } catch (A | B $e) { .. }`: the block in a closure that returns its error; the
    /// catches, in order, see the exception as PHP's `catch` does (before Laravel's
    /// prepareException: a model that wasn't found is still Eloquent's); one that matches runs,
    /// and an error no catch takes (or a catch that ends without leaving) is thrown on. The
    /// variables the block declares for the code after it are declared before it.
    fn try_stmt(&mut self, t: &cognate_gen::body::try_::TryS) -> R<()> {
        for (name, ty) in &t.declared {
            let go = self.typ(ty)?;
            let v = local(name);
            self.line(&format!("var {v} {go}"));
            self.line(&format!("_ = {v}"));
            self.declare(name, ty.clone());
        }
        let mut sub = self.sub(Mode::Function { zero: None });
        let rendered = sub.stmts(&t.body);
        sub.with_passed(rendered)?;
        if !terminates(&t.body) {
            sub.line("return nil");
        }
        if sub.tenant {
            // Cognate's rules leave a tenant started in a `try` block a gap for every target
            // (the Rust target can't carry it out of the block), so the Go one doesn't either.
            return unsupported("a call that may start a tenant inside a `try` block", "");
        }
        self.tmp = sub.tmp;
        self.imports.extend(std::mem::take(&mut sub.imports));
        self.adapters.append(&mut sub.adapters);
        if self.tiny.is_none() {
            self.tiny = sub.tiny.take();
        }
        self.reads_input |= sub.reads_input;
        // The error goes by the IR's name for it (`TryS::error`): `throw $e` of a caught
        // exception (AppE::Rethrow) returns it as it came.
        let err = local(&t.error);
        self.line(&format!("if {err} := func() (cognate_raised error) {{"));
        self.line("\tdefer php.Raised(&cognate_raised)");
        self.out.push_str(&sub.out);
        self.line(&format!("}}(); {err} != nil {{"));
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        self.declare(&t.error, Ty::Exc("Throwable".to_owned()));
        self.uses("app/php");
        let caught = self.temp();
        self.line(&format!("{caught} := php.Caught({err})"));
        self.line(&format!("_ = {caught}"));
        for c in &t.catches {
            if c.foreign_fails_closed {
                // An error the generated code didn't raise as PHP's (php.RaisedAsPHP: a database
                // error the runtime doesn't model) may be what this catch names in PHP: 501
                // (Cognate's body_try.rs), an error no catch takes.
                self.line(&format!("if !php.RaisedAsPHP({caught}) {{"));
                self.depth += 1;
                self.fail_line(&format!(
                    "php.NotTranslatedHere({})",
                    quote("a catch of an error the generated code doesn't raise as PHP's")
                ));
                self.depth -= 1;
                self.line("}");
            }
            let cond: Vec<String> = c
                .classes
                .iter()
                .map(|class| format!("{caught}.InstanceOf({})", quote(class)))
                .collect();
            self.line(&format!("if {} {{", cond.join(" || ")));
            self.depth += 1;
            self.push_scope(BTreeMap::new());
            if let Some(v) = &c.var {
                let name = local(v);
                self.line(&format!("{name} := {caught}"));
                self.line(&format!("_ = {name}"));
                self.declare(v, Ty::Exc(c.classes.first().cloned().unwrap_or_default()));
            }
            let body = self.stmts(&c.body);
            self.pop_scope();
            self.depth -= 1;
            if let Err(e) = body {
                self.pop_scope();
                return Err(e);
            }
            self.line("}");
        }
        self.pop_scope();
        self.fail_line(&err);
        self.depth -= 1;
        self.line("}");
        Ok(())
    }

    /// A middleware's own statement elsewhere is a construct the target doesn't render.
    fn in_middleware(&self, what: &str) -> R<()> {
        if matches!(self.mode, Mode::Middleware) {
            Ok(())
        } else {
            unsupported(format!("{what} outside a middleware"), "")
        }
    }

    /// `firstOrCreate()` / `updateOrCreate()` (Cognate's `body_upsert.rs`): php.FirstOrCreate
    /// finds the row by the find's columns or inserts the find's and the values' columns with
    /// the timestamps the IR gives; for `updateOrCreate()`, a found row whose values differ
    /// (Eloquent's `originalIsEquivalent`, here the typed `===` Cognate's `Cmp::Eq` stands for,
    /// an `array` cast's decoded values, `Cmp::Json`, and the whole seconds of a date attribute,
    /// `Cmp::Time`) is updated with every value and `updated_at` (`touch`) through a keyed query,
    /// and the model takes them (Cognate's `upsert.rs`). A JSON column is written as its
    /// cast encodes it (`json_column`), and a created model holds that text. The model and
    /// whether this call created it. The observers of a create run in php.FirstOrCreateWith
    /// (`upsert_hooks`), the ones of a found row's save after its update. A JSON column to find
    /// by, an array value of another column, a change check of another kind and an observer that
    /// reads `getChanges()` fail closed.
    fn upsert(&mut self, u: &Upsert) -> R<(String, String)> {
        if let Some(c) = &u.connection {
            let central_key = c == "config:tenancy.database.central_connection";
            let observed = [&u.before, &u.on_created, &u.on_updated, &u.on_saved]
                .iter()
                .any(|calls| !calls.is_empty());
            let mut central = u.clone();
            central.connection = None;
            let current = observed.then(|| self.hold("r".to_owned()));
            if let Some(current) = &current {
                self.line(&format!("_ = {current}"));
            }
            let made = u.with_created.then(|| self.temp());
            if let Some(made) = &made {
                self.line(&format!("var {made} bool"));
                self.line(&format!("_ = {made}"));
            }
            let outer = std::mem::replace(&mut self.current, current);
            let around = std::mem::replace(&mut self.made, made.clone());
            let written = self.central(
                &E::App(Box::new(AppE::Upsert(Box::new(central)))),
                central_key.then_some(CENTRAL_KEY),
            );
            self.current = outer;
            self.made = around;
            return Ok((written?.0, made.unwrap_or_else(|| "false".to_owned())));
        }
        let made = self.made.take();
        if u.changes.is_some() {
            return unsupported(
                "an upsert whose observers read the changes",
                u.model.clone(),
            );
        }
        let m = self.model(&u.model)?;
        let table = m.table.clone();
        let Some(key) = m.fields.iter().find(|f| f.name == "id" || f.key) else {
            return unsupported("an upsert on a model without a key", u.model.clone());
        };
        let key_field = model_field(m, &key.name.clone());
        let key_column = model_column(m, &key.name.clone());
        let columns: Vec<(String, String, bool)> = m
            .fields
            .iter()
            .map(|f| (f.name.clone(), model_column(m, &f.name), f.nullable))
            .collect();
        let is_json = |name: &str| {
            m.fields
                .iter()
                .any(|f| f.name == name && f.ty == FieldType::Json)
        };
        let field_of = |name: &str| columns.iter().find(|(f, _, _)| f == name).cloned();
        let mut find = Vec::new();
        // On MySQL the search is PHP's statement, its clauses in the order the app wrote them.
        let mut clauses = String::new();
        // The new model's attributes, for the observers that run before the insert: the field,
        // the variable that holds its value and whether it is a time.
        let mut draft: Vec<(String, String, bool)> = Vec::new();
        for (f, v) in &u.find {
            let Some((_, col, _)) = field_of(f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            if is_json(f) {
                return unsupported("an upsert that finds by a JSON column", f.clone());
            }
            let (code, ty) = self.expr(v)?;
            if writes_array(&ty) {
                return unsupported("an upsert of an array value", format!("{f}: {ty:?}"));
            }
            // A column value (`AppE::Column`), in the column's form already.
            let mut code = bare(code);
            if !u.before.is_empty() && !u.values.iter().any(|(x, _)| x == f) {
                code = self.hold_column(m, f, code);
                draft.push((model_field(m, f), code.clone(), is_time(&ty)));
            }
            let bound = self.float_param(code, &ty);
            let held = self.hold(bound);
            let _ = write!(clauses, ".Where({}, \"=\", {held})", quote(&col));
            find.push(format!("{}: {held}", quote(&col)));
        }
        let mut values = Vec::new();
        let mut written = Vec::new();
        for (f, v) in &u.values {
            let Some((_, col, nullable)) = field_of(f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            let (code, ty) = self.field_value(m, f, v)?;
            if writes_array(&ty) {
                return unsupported(
                    "an upsert of an array value (PHP's insert flattens it, its update encodes it)",
                    format!("{f}: {ty:?}"),
                );
            }
            let held = self.hold_column(m, f, bare(code));
            draft.push((model_field(m, f), held.clone(), is_time(&ty)));
            let bound = self.float_param(held.clone(), &ty);
            values.push(format!("{}: {bound}", quote(&col)));
            written.push((f.clone(), col, nullable, held, ty));
        }
        let mut stamps = Vec::new();
        for (f, e) in &u.stamps {
            let Some((_, col, _)) = field_of(f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            let (code, ty) = self.expr(e)?;
            if !is_time(&ty) {
                return unsupported("a timestamp that isn't a time", format!("{f}: {ty:?}"));
            }
            stamps.push(format!("{}: {}", quote(&col), bare(code)));
        }
        let model = u.model.clone();
        self.uses("app/php");
        self.uses("app/models");
        self.uses("go.laravel.com/db");
        let json: Vec<(String, String)> = written
            .iter()
            .filter(|(f, ..)| is_json(f))
            .map(|(f, _, _, held, _)| (model_field(m, f), held.clone()))
            .collect();
        let (call, hooks) = match self.upsert_hooks(u, &draft, &json)? {
            Some((before, after)) => ("FirstOrCreateWith", format!(", {before}, {after}")),
            None => ("FirstOrCreate", String::new()),
        };
        let mv = self.temp();
        let cv = self.temp();
        let all: Vec<String> = values.iter().chain(&stamps).cloned().collect();
        if self.cx.app.driver != cognate_gen::ir::Driver::MySql {
            clauses.clear();
        }
        if u.live_only {
            clauses.push_str(".WhereNull(\"deleted_at\")");
        }
        let scope = if !clauses.is_empty() {
            self.uses("go.laravel.com/model");
            let kept = self.query_closure(&model, &clauses);
            format!(", {kept}")
        } else {
            String::new()
        };
        self.line(&format!(
            "{mv}, {cv}, err := php.{call}[models.{model}](r, {}, db.Values{{{}}}, db.Values{{{}}}{hooks}{scope})",
            quote(&table),
            find.join(", "),
            all.join(", ")
        ));
        self.line("if err != nil {");
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        self.line(&format!("_ = {cv}"));
        if let Some(made) = made {
            self.line(&format!("{made} = {cv}"));
        }
        // The observers after the insert see the text too: `upsert_hooks` gave it to them.
        if !json.is_empty() && u.on_created.is_empty() && u.on_saved.is_empty() {
            self.line(&format!("if {cv} {{"));
            self.depth += 1;
            for (field, held) in &json {
                self.line(&format!("{mv}.{field} = {held}"));
            }
            self.depth -= 1;
            self.line("}");
        }
        // `save()` of the found row fires `saved` whether an attribute changed or not.
        let saves = u.update && !u.on_saved.is_empty();
        if saves {
            self.line(&format!("if !{cv} {{"));
            self.depth += 1;
        }
        if u.update && !written.is_empty() {
            if u.compare.len() != written.len() {
                return unsupported(
                    "an updateOrCreate() without a change check per value",
                    model,
                );
            }
            let mut dirty = Vec::new();
            for ((f, _, _, held, ty), cmp) in written.iter().zip(&u.compare) {
                self.check_tiny(m, f, &mv);
                let go_field = format!("{mv}.{}", model_field(self.model(&model)?, f));
                let Some(field) = m.fields.iter().find(|x| x.name == *f) else {
                    return unsupported("a model field the IR doesn't list", f.clone());
                };
                dirty.push(change_check(field, ty, *cmp, held, &go_field)?);
            }
            if saves {
                self.line(&format!("if {} {{", dirty.join(" || ")));
            } else {
                self.line(&format!("if !{cv} && ({}) {{", dirty.join(" || ")));
            }
            self.depth += 1;
            let mut sets = Vec::new();
            let mut changed = Vec::new();
            for ((value, check), (_, col, ..)) in values.into_iter().zip(&dirty).zip(&written) {
                let at = quote(col);
                let Some(bound) = value.strip_prefix(&format!("{at}: ")) else {
                    return unsupported("an updateOrCreate() value of another column", value);
                };
                changed.push((at, bound.to_owned(), check.clone()));
            }
            let mut touched = None;
            if let Some(t) = &u.touch {
                let (code, ty) = self.expr(t)?;
                if !is_time(&ty) {
                    return unsupported("an updated_at that isn't a time", format!("{ty:?}"));
                }
                let Some((_, col, _)) = field_of("updated_at") else {
                    return unsupported("a model field the IR doesn't list", "updated_at");
                };
                let now = self.hold(bare(code));
                let kept = self.stamp(
                    &now,
                    &ty,
                    &format!("{mv}.{}", model_field(self.model(&model)?, "updated_at")),
                );
                sets.push(format!("{}: {kept}", quote(&col)));
                touched = Some(now);
            }
            let m = self.model(&model)?;
            let rows = self.rows_to_update(m, &sets);
            let sets = self.changed_values(sets, &changed);
            self.line(&format!(
                "if _, err := {rows}.Where({}, \"=\", {mv}.{key_field}).Update(r, {sets}); err != nil {{",
                quote(&key_column)
            ));
            self.depth += 1;
            self.fail_line("err");
            self.depth -= 1;
            self.line("}");
            for (f, _, _, held, ty) in &written {
                let go_field = model_field(self.model(&model)?, f);
                if is_time(ty) {
                    // A time as Eloquent reads back what it wrote (php.FromDB).
                    self.line(&format!("{mv}.{go_field} = php.FromDB({held})"));
                } else {
                    self.line(&format!("{mv}.{go_field} = {held}"));
                }
            }
            // The model holds the time Eloquent reads back from what it wrote (the value is
            // the column's wall clock already: php.FromDB).
            if let Some(now) = touched {
                let go_field = model_field(self.model(&model)?, "updated_at");
                self.line(&format!("{mv}.{go_field} = php.FromDB({now})"));
            }
            self.observers(&u.on_updated, &model, &mv)?;
            self.depth -= 1;
            if u.compare.iter().any(|c| c.shown()) {
                self.line(&if saves {
                    "} else {".to_owned()
                } else {
                    format!("}} else if !{cv} {{")
                });
                for ((f, _, _, held, _), _) in
                    written.iter().zip(&u.compare).filter(|(_, c)| c.shown())
                {
                    let go_field = model_field(self.model(&model)?, f);
                    self.line(&format!("\t{mv}.{go_field} = php.FromDB({held})"));
                }
            }
            self.line("}");
        }
        if saves {
            self.observers(&u.on_saved, &model, &mv)?;
            self.depth -= 1;
            self.line("}");
        }
        Ok((mv, cv))
    }

    /// A column's value in a variable of the field's type: Go gives `nil` no type of its own.
    fn hold_column(&mut self, m: &Model, name: &str, code: String) -> String {
        match m.fields.iter().find(|x| x.name == name) {
            Some(field) if code == "nil" => {
                let held = self.temp();
                let (go, time) = super::models::field_type(&field.ty, field.nullable);
                if time {
                    self.uses("time");
                }
                self.line(&format!("var {held} {go}"));
                held
            }
            _ => self.hold(code),
        }
    }

    /// The calls of an upsert's observers on the model in the Go variable `held`.
    fn observers(&mut self, calls: &[E], model: &str, held: &str) -> R<()> {
        self.push_scope(BTreeMap::new());
        self.narrow(UPSERTED, Ty::Model(model.to_owned()), held.to_owned());
        let back = !calls.is_empty() && self.current.is_some();
        if back {
            self.line("{");
            self.depth += 1;
            self.in_current("r := r");
        }
        let done = self.calls(calls);
        if back {
            self.depth -= 1;
            self.line("}");
        }
        self.pop_scope();
        done
    }

    /// Goes back to the connection that was current before a write on the central one, if this is
    /// in one: `own` first gives the block a request of its own.
    fn in_current(&mut self, own: &str) {
        if let Some(current) = self.current.clone() {
            self.uses("app/php");
            if !own.is_empty() {
                self.line(own);
            }
            self.line(&format!("r = php.InCurrent(r, {current})"));
        }
    }

    /// Observer calls, each a statement: a call lifts its own statement and leaves `nil`, so only
    /// a value is discarded, as a statement's is (`S::Expr`); `_ = nil` doesn't build.
    fn calls(&mut self, calls: &[E]) -> R<()> {
        for e in calls {
            let (code, _) = self.expr(e)?;
            if !is_plain_name(&code) || code.starts_with("cognate_go") {
                self.line(&format!("_ = {}", bare(code)));
            }
        }
        Ok(())
    }

    /// The observers of an upsert's create as php.FirstOrCreateWith's two closures (`nil` for
    /// none), in variables of their own: the ones before the insert read the new model in memory
    /// (`draft`: the field, the variable of its value, whether it is a time), the ones after it the
    /// stored row, with its JSON columns' text as the cast wrote it (`json`) and, when one reads
    /// `getAttributes()`, the raw attributes the create left. `None`: the create has no observer.
    fn upsert_hooks(
        &mut self,
        u: &Upsert,
        draft: &[(String, String, bool)],
        json: &[(String, String)],
    ) -> R<Option<(String, String)>> {
        if u.before.is_empty() && u.on_created.is_empty() && u.on_saved.is_empty() {
            return Ok(None);
        }
        let model = u.model.clone();
        let mut before = "nil".to_owned();
        if !u.before.is_empty() {
            let body = self.hook(None, |g| {
                let fields: Vec<String> = draft
                    .iter()
                    .map(|(field, held, time)| {
                        if *time {
                            format!("{field}: php.FromDB({held})")
                        } else {
                            format!("{field}: {held}")
                        }
                    })
                    .collect();
                let new = g.hold(format!("models.{model}{{{}}}", fields.join(", ")));
                g.line(&format!("_ = {new}"));
                g.narrow(
                    cognate_gen::body::hooks::DRAFT,
                    Ty::Model(model.clone()),
                    new,
                );
                g.calls(&u.before)
            })?;
            before = self.temp();
            self.line(&format!("{before} := func(ctx context.Context) error {{"));
            self.out.push_str(&body);
            self.line("}");
        }
        let mut after = "nil".to_owned();
        if !u.on_created.is_empty() || !u.on_saved.is_empty() {
            let row = self.temp();
            let body = self.hook(Some(&row), |g| {
                for (field, held) in json {
                    g.line(&format!("{row}.{field} = {held}"));
                }
                g.narrow(UPSERTED, Ty::Model(model.clone()), row.clone());
                if let Some(attrs) = &u.created_raw {
                    let (raw, _) = g.raw_attributes(UPSERTED, attrs, &[])?;
                    let raw = g.hold(raw);
                    g.line(&format!("_ = {raw}"));
                    g.narrow(app::RAW_ATTRIBUTES, Ty::Json, raw);
                }
                g.calls(&u.on_created)?;
                g.calls(&u.on_saved)
            })?;
            after = self.temp();
            self.line(&format!(
                "{after} := func(ctx context.Context, {row} models.{model}) (models.{model}, error) {{"
            ));
            self.out.push_str(&body);
            self.line("}");
        }
        Ok(Some((before, after)))
    }

    /// The body of a closure run on a context of its own (a savepoint's), which returns `value`,
    /// if any, and an error.
    fn hook(&mut self, value: Option<&str>, body: impl FnOnce(&mut Self) -> R<()>) -> R<String> {
        let mut sub = self.sub(Mode::Function {
            zero: value.map(str::to_owned),
        });
        sub.uses("go.laravel.com/web");
        sub.line("r := r.WithContext(ctx)");
        sub.line("_ = r");
        sub.in_current("");
        sub.push_scope(BTreeMap::new());
        body(&mut sub)?;
        match value {
            Some(v) => sub.line(&format!("return {v}, nil")),
            None => sub.line("return nil"),
        }
        if sub.tenant {
            // The closure goes on with a request of its own, as DB::transaction()'s does.
            return unsupported("a call that may start a tenant in an observer", "");
        }
        self.uses("context");
        Ok(self.absorb(sub))
    }

    /// What a closure rendered on its own (`sub`) leaves with its enclosing body, and its code.
    fn absorb(&mut self, mut sub: Self) -> String {
        self.tmp = sub.tmp;
        self.imports.extend(std::mem::take(&mut sub.imports));
        self.adapters.append(&mut sub.adapters);
        if self.tiny.is_none() {
            self.tiny = sub.tiny.take();
        }
        self.reads_input |= sub.reads_input;
        sub.out
    }

    /// `getAttributes()` or `getChanges()` of the model in `var` (`AppE::RawAttributes`): the
    /// attributes as PHP holds them, in PHP's order; one in `when` only when its flag is set.
    fn raw_attributes(
        &mut self,
        var: &str,
        attrs: &[(String, String, &'static str)],
        when: &[(String, String)],
    ) -> R<(String, Ty)> {
        let (m, held) = self.model_var(var, "the raw attributes of a value that isn't a model")?;
        self.uses("app/php");
        let mut parts = Vec::new();
        for (key, field, kind) in attrs {
            let value = if *kind == "null" {
                "nil".to_owned()
            } else if *kind == "given_json" {
                // The value as given: `field` names the variable that holds it.
                self.expr(&E::Var(field.clone(), Ty::Json))?.0
            } else {
                let Some(f) = m.fields.iter().find(|x| &x.name == field) else {
                    return unsupported("a model field the IR doesn't list", field.clone());
                };
                let read = format!("{held}.{}", model_field(m, field));
                let time = matches!(f.ty, FieldType::Timestamp | FieldType::DateTime);
                match *kind {
                    "text" | "opt_text" | "hashed" | "int" | "opt_int" | "bool" | "opt_bool"
                    | "json_cast" | "opt_json_cast" => {
                        self.check_tiny(m, field, &held);
                        if f.nullable {
                            format!("php.OptJSON({read})")
                        } else {
                            read
                        }
                    }
                    // A date given as text (`wall`) is held as the text the column gets, which the
                    // field reads back as this wall clock.
                    "time" | "opt_time" | "wall" | "opt_wall" if time && f.nullable => {
                        format!("php.OptDateTimeText({read})")
                    }
                    "time" | "opt_time" | "wall" | "opt_wall" if time => {
                        format!("php.CarbonFormat({read}, \"Y-m-d H:i:s\")")
                    }
                    _ => {
                        return unsupported(
                            "a raw attribute of this kind",
                            format!("{}: {kind}", m.name),
                        );
                    }
                }
            };
            let flag = when.iter().find(|(k, _)| k == key).map(|(_, f)| f.clone());
            parts.push((key.clone(), value, flag));
        }
        if parts.iter().all(|(_, _, flag)| flag.is_none()) {
            let entries: Vec<String> = parts
                .iter()
                .map(|(k, v, _)| format!("{{Key: {}, Value: {v}}}", quote(k)))
                .collect();
            return Ok((format!("php.Object{{{}}}", entries.join(", ")), Ty::Json));
        }
        unsupported(
            "the raw attributes only some of which changed",
            m.name.clone(),
        )
    }

    /// `$model->forceFill([...])->save()` on a model with an `id` key: the columns written
    /// through a keyed query (updated_at as the values give it, Cognate's `keyed_update`), then
    /// the same values on the model.
    fn update(&mut self, var: &str, fields: &[(String, E)], model: Option<&str>) -> R<()> {
        let Some(model) = model else {
            return unsupported("a forceFill()->save() on a model without an id key", "");
        };
        let m = self.model(model)?;
        match self.lookup(var) {
            Some(Ty::Model(x)) if x == model => {}
            other => {
                return unsupported(
                    "a forceFill()->save() on a value that may be null",
                    format!("{other:?}"),
                );
            }
        }
        let target = self.go_name(var);
        let mut values = Vec::new();
        let mut sets = Vec::new();
        for (f, v) in fields {
            let Some(field) = m.fields.iter().find(|x| &x.name == f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            let want = match field.ty {
                FieldType::Timestamp | FieldType::DateTime | FieldType::Date => Ty::Time,
                FieldType::Text | FieldType::Uuid => Ty::Str,
                FieldType::I16 | FieldType::I32 | FieldType::I64 => Ty::Int,
                FieldType::F32 | FieldType::F64 => Ty::Float,
                FieldType::Bool => Ty::Bool,
                ref other => {
                    return unsupported(
                        "a forceFill() of a column of this type",
                        format!("{other:?}"),
                    );
                }
            };
            let (code, vt) = self.expr(v)?;
            if vt != want {
                return unsupported(
                    "a forceFill() value of another type",
                    format!("{f}: {vt:?}"),
                );
            }
            let held = self.temp();
            self.line(&format!("{held} := {}", bare(code)));
            let bound = self.db_binding(held.clone(), &vt);
            sets.push(format!("{}: {bound}", quote(&model_column(m, f))));
            values.push((model_field(m, f), held, field.nullable, want == Ty::Time));
        }
        self.uses("go.laravel.com/db");
        let rows = self.rows_to_update(m, &sets);
        let t = self.temp();
        self.line(&format!(
            "{t}, err := {rows}.Where(\"id\", \"=\", {target}.ID).Update(r, db.Values{{{}}})",
            sets.join(", ")
        ));
        self.line("if err != nil {");
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        self.line(&format!("_ = {t}"));
        for (field, held, nullable, time) in &values {
            // The model then holds the time Eloquent reads back from what it wrote.
            let held = if *time {
                format!("php.ModelTime({held})")
            } else {
                held.clone()
            };
            if *nullable {
                self.uses("app/php");
                self.line(&format!("{target}.{field} = php.Ptr({held})"));
            } else {
                self.line(&format!("{target}.{field} = {held}"));
            }
        }
        Ok(())
    }

    /// Whether what the request sent for a column differs from the attribute the model holds
    /// (Cognate's `Cmp::Sent`), before the column's conversion.
    fn sent_check(&mut self, field: &cognate_gen::ir::Field, v: &E, attribute: &str) -> R<String> {
        let Some((sent, day)) = cognate_gen::body::number::sent_value(v) else {
            return unsupported(
                "a change check of what the request sent",
                field.name.clone(),
            );
        };
        let (code, ty) = self.expr(sent)?;
        self.uses("app/php");
        let (code, attribute) = (bare(code), attribute.to_owned());
        Ok(match (day, &ty, field.nullable) {
            (true, Ty::Str, true) => format!("php.DayChanged(php.Ptr({code}), {attribute})"),
            (true, Ty::Str, false) => {
                format!("php.DayChanged(php.Ptr({code}), php.Ptr({attribute}))")
            }
            (true, Ty::Opt(x), true) if **x == Ty::Str => {
                format!("php.DayChanged({code}, {attribute})")
            }
            (false, Ty::Json, true) => format!("php.SentChanged({code}, php.OptJSON({attribute}))"),
            (false, Ty::Json, false) => format!("php.SentChanged({code}, {attribute})"),
            _ => {
                return unsupported(
                    "a change check of what the request sent",
                    format!("{}: {ty:?}", field.name),
                );
            }
        })
    }

    /// `$m->update([...])` (Cognate's `AppS::Fill`): Eloquent's `fill()->save()`. When a value
    /// differs from its attribute (isDirty()), the values and `updated_at` are written by the
    /// model's key and the variable takes them, then the `updated` observers run. A key the
    /// request may have left out (`sent`) neither counts nor is written when it did.
    fn fill(
        &mut self,
        var: &str,
        model: &str,
        sets: &[(String, E, Cmp)],
        sent: &[(String, E)],
        touch: Option<&E>,
        on_updated: &[E],
    ) -> R<()> {
        let (m, target) = self.model_var(var, "update() of a value that isn't a model")?;
        let Some(key) = m.fields.iter().find(|f| f.name == "id" || f.key) else {
            return unsupported("update() of a model without a key", model.to_owned());
        };
        self.uses("app/php");
        self.uses("go.laravel.com/db");
        let values = self.hold("db.Values{}".to_owned());
        let dirty = self.hold("false".to_owned());
        // The columns another one is set with, and whether each changed.
        let mut changed = BTreeMap::new();
        for of in sent.iter().filter_map(|(_, c)| app::fill_changed(c)) {
            if !changed.contains_key(of) {
                let flag = self.hold("false".to_owned());
                changed.insert(of.to_owned(), flag);
            }
        }
        // How the model takes each value, run where the row was written.
        let mut takes = Vec::new();
        // The ones it takes when nothing changed too (`Cmp::shown`).
        let mut shown = Vec::new();
        for (f, v, cmp) in sets {
            let Some(field) = m.fields.iter().find(|x| x.name == *f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            self.check_tiny(m, f, &target);
            let has = match sent.iter().find(|(x, _)| x == f) {
                Some((_, c)) => match app::fill_changed(c).and_then(|of| changed.get(of)) {
                    Some(flag) => Some(flag.clone()),
                    None => {
                        let has = bare(self.expr(c)?.0);
                        Some(self.hold(has))
                    }
                },
                None => None,
            };
            let go_field = format!("{target}.{}", model_field(m, f));
            let kept = self.temp();
            if let Some(has) = &has {
                self.line(&format!("{kept} := {go_field}"));
                self.line(&format!("if {has} {{"));
                self.depth += 1;
                self.push_scope(BTreeMap::new());
            }
            let done = (|| -> R<String> {
                let (code, ty) = self.field_value(m, f, v)?;
                if writes_array(&ty) {
                    return unsupported(
                        "an update() of an array value (PHP's insert flattens it)",
                        format!("{f}: {ty:?}"),
                    );
                }
                let code = bare(code);
                let held = if code == "nil" {
                    // Go gives `nil` no type of its own.
                    let held = self.temp();
                    let (go, time) = super::models::field_type(&field.ty, field.nullable);
                    if time {
                        self.uses("time");
                    }
                    self.line(&format!("var {held} {go}"));
                    held
                } else {
                    self.hold(code)
                };
                let differs = if *cmp == Cmp::Sent {
                    self.sent_check(field, v, &go_field)?
                } else {
                    change_check(field, &ty, *cmp, &held, &go_field)?
                };
                let bound = self.float_param(held.clone(), &ty);
                let set = format!("{values}[{}] = {bound}", quote(&model_column(m, f)));
                let differs = match changed.get(f) {
                    Some(flag) => {
                        self.line(&format!("{flag} = {differs}"));
                        flag.clone()
                    }
                    None => differs,
                };
                // Another request may have written a column this one leaves as it read it.
                self.line(&format!("if {differs} {{"));
                self.line(&format!("\t{set}"));
                self.line(&format!("\t{dirty} = true"));
                self.line("}");
                // A time as Eloquent reads back what it wrote (php.FromDB).
                let takes = if is_time(&ty) {
                    format!("php.FromDB({held})")
                } else {
                    held
                };
                Ok(takes)
            })();
            if has.is_some() {
                self.pop_scope();
            }
            let taken = done?;
            if has.is_some() {
                self.line(&format!("{kept} = {taken}"));
                self.depth -= 1;
                self.line("}");
                takes.push(format!("{go_field} = {kept}"));
            } else {
                takes.push(format!("{go_field} = {taken}"));
            }
            if cmp.shown() {
                shown.extend(takes.last().cloned());
            }
        }
        self.line(&format!("if {dirty} {{"));
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        let result = (|| -> R<()> {
            if let Some(t) = touch {
                let (code, ty) = self.expr(t)?;
                if !is_time(&ty) {
                    return unsupported("an updated_at that isn't a time", format!("{ty:?}"));
                }
                let now = self.hold(bare(code));
                let kept = self.stamp(
                    &now,
                    &ty,
                    &format!("{target}.{}", model_field(m, "updated_at")),
                );
                self.line(&format!(
                    "{values}[{}] = {kept}",
                    quote(&model_column(m, "updated_at"))
                ));
                takes.push(format!(
                    "{target}.{} = php.FromDB({now})",
                    model_field(m, "updated_at")
                ));
            }
            let stamp = touch.map(|_| format!("{}: ", quote("updated_at")));
            let rows = self.rows_to_update(m, stamp.as_slice());
            self.line(&format!(
                "if _, err := {rows}.Where({}, \"=\", {target}.{}).Update(r, {values}); err != nil {{",
                quote(&model_column(m, &key.name)),
                model_field(m, &key.name)
            ));
            self.depth += 1;
            self.fail_line("err");
            self.depth -= 1;
            self.line("}");
            for t in &takes {
                self.line(t);
            }
            for e in on_updated {
                let (code, _) = self.expr(e)?;
                if !is_plain_name(&code) || code.starts_with("cognate_go") {
                    self.line(&format!("_ = {}", bare(code)));
                }
            }
            Ok(())
        })();
        self.pop_scope();
        self.depth -= 1;
        result?;
        if !shown.is_empty() {
            self.line("} else {");
            for t in &shown {
                self.line(&format!("\t{t}"));
            }
        }
        self.line("}");
        Ok(())
    }

    /// A write to a model variable (Cognate's `AppS::Write`): `increment()` / `decrement()` (`+=`
    /// and `-=`; `+=?` and `-=?` on a nullable column). `$model->update([...])` comes as
    /// `AppS::Fill`, with its change check, or as a gap. The columns go through a keyed query, then the model variable takes the
    /// same values, as the Rust target's `keyed_update` does (Cognate's laravel_rust.rs). A
    /// value is the one `column()` writes (php.DBTime for a time), and the model holds a time as
    /// Eloquent reads it back (php.FromDB). An increment adds in the database (`"column" + n`,
    /// so NULL stays NULL, as Laravel's query does) and on the model (PHP's `null + n` is `n`).
    /// The observers run after it (Cognate's separate statements).
    /// `$m->refresh()` (Cognate's `AppS::Refresh`): the model read again by its key, as PHP's
    /// `firstOrFail()` of it, so a row that is gone is ModelNotFoundException for `class`
    /// without a key. Only the row lookup uses the writer. Eloquent then
    /// reloads the previous model's top-level relations on the normal connection.
    fn refresh(&mut self, var: &str, model: &str, class: &str) -> R<()> {
        let m = self.model(model)?;
        let Some(key) = m.fields.iter().find(|f| f.name == "id" || f.key) else {
            return unsupported("refresh() of a model without a key", model.to_owned());
        };
        match self.lookup(var) {
            Some(Ty::Model(x)) if x == model => {}
            other => {
                return unsupported(
                    "refresh() of a model variable that may be null",
                    format!("{other:?}"),
                );
            }
        }
        let column = quote(&model_column(m, &key.name));
        let field = model_field(m, &key.name);
        let target = self.go_name(var);
        self.uses("go.laravel.com/db");
        self.uses("go.laravel.com/model");
        self.uses("app/models");
        self.uses("app/php");
        let t = self.fallible(format!(
            "php.FirstOrFail(db.Writer(r), model.Query[models.{model}]().Where({column}, \"=\", {target}.{field}), {})",
            quote(class)
        ));
        if let Some(method) = super::models::loaded_relations_method(m) {
            let names = self.temp();
            self.line(&format!(
                "if {names} := {target}.{method}(); len({names}) != 0 {{"
            ));
            self.depth += 1;
            let loaded = self.fallible(format!("php.Load(r, {t}, {names}...)"));
            self.line(&format!("{t} = {loaded}"));
            self.depth -= 1;
            self.line("}");
        }
        self.line(&format!("{target} = {t}"));
        Ok(())
    }

    /// `$m->fresh()` (Cognate's `AppE::Fresh`): the model read again by its key, null when its
    /// row is gone (`find()`), as the Rust target does: without relations loaded.
    fn fresh(&mut self, model: &str, of: &E) -> R<(String, Ty)> {
        let m = self.model(model)?;
        let Some(key) = m.fields.iter().find(|f| f.name == "id" || f.key) else {
            return unsupported("fresh() of a model without a key", model.to_owned());
        };
        let field = model_field(m, &key.name);
        let (code, ty) = self.expr(of)?;
        if ty != Ty::Model(model.to_owned()) {
            return unsupported("fresh() of a value that may be null", format!("{ty:?}"));
        }
        self.uses("go.laravel.com/db");
        self.uses("app/models");
        self.uses("app/php");
        let t = self.fallible(format!(
            "php.Find[models.{model}](db.Writer(r), ({}).{field})",
            bare(code)
        ));
        Ok((t, Ty::OptModel(model.to_owned())))
    }

    /// The model variable and its model, for an attribute write (`SetField`, `Save`).
    fn model_var(&self, var: &str, what: &str) -> R<(&'c Model, String)> {
        match self.lookup(var) {
            Some(Ty::Model(m)) => {
                let m = m.clone();
                Ok((self.model(&m)?, self.go_name(var)))
            }
            other => unsupported(what.to_owned(), format!("{other:?}")),
        }
    }

    /// `AppS::Snapshot`: an attribute's value before its first change (Eloquent's `original`),
    /// held for `save()`'s change check, as the Rust target's `cognate_was_*`.
    fn snapshot(&mut self, var: &str, field: &str) -> R<()> {
        let (m, target) = self.model_var(var, "an attribute of a value that isn't a model")?;
        if !m.fields.iter().any(|f| f.name == field) {
            return unsupported("a model field the IR doesn't list", field.to_owned());
        }
        self.check_tiny(m, field, &target);
        let t = self.temp();
        self.line(&format!("{t} := {target}.{}", model_field(m, field)));
        self.line(&format!("_ = {t}"));
        self.snapshots
            .insert((golang::snake(var), field.to_owned()), t);
        Ok(())
    }

    /// `AppS::SetField`: `$m->attribute = value` (the value in its column's form, Cognate's
    /// `column()`), or `+=` / `-=` of an integer one; a time as Eloquent reads it back.
    fn set_field(&mut self, var: &str, field: &str, op: &str, value: &E) -> R<()> {
        let (m, target) = self.model_var(var, "an attribute set on a value that isn't a model")?;
        let Some(f) = m.fields.iter().find(|f| f.name == field) else {
            return unsupported("a model field the IR doesn't list", field.to_owned());
        };
        let time = matches!(
            f.ty,
            FieldType::Timestamp | FieldType::DateTime | FieldType::Date
        );
        let go = model_field(m, field);
        let (code, _) = self.field_value(m, field, value)?;
        let code = bare(code);
        match op {
            // `nil` as it is: php.FromDB can't tell its type from it.
            "=" if time && code != "nil" => {
                self.uses("app/php");
                self.line(&format!("{target}.{go} = php.FromDB({code})"));
            }
            "=" => self.line(&format!("{target}.{go} = {code}")),
            "+=" | "-=" if !f.nullable && !time => {
                self.uses("app/php");
                let f = if op == "+=" { "ColumnAdd" } else { "ColumnSub" };
                self.line(&format!("{target}.{go} = php.{f}({target}.{go}, {code})"));
            }
            "+=!" | "-=!" if !f.nullable && !time => {
                self.uses("app/php");
                let minus = op == "-=!";
                let t = self.fallible(format!("php.SavedSum({target}.{go}, {code}, {minus})"));
                self.line(&format!("{target}.{go} = {t}"));
            }
            other => {
                return unsupported(
                    "an attribute write of this operator",
                    format!("{field} {other}"),
                );
            }
        }
        Ok(())
    }

    /// `AppS::Save`: `$m->save()` after attribute writes. When an attribute differs from its
    /// original (isDirty()), the changed ones and `updated_at` are written by the model's key,
    /// then the `updated` observers run, as Eloquent's performUpdate() and the Rust target do.
    /// An `array` cast compares the decoded values (php.JSONChanged). `getChanges()` in an
    /// observer isn't rendered.
    fn save(
        &mut self,
        var: &str,
        model: &str,
        fields: &[(String, Cmp)],
        touch: Option<&E>,
        on_updated: &[E],
        reads_changes: bool,
    ) -> R<()> {
        if reads_changes {
            return unsupported(
                "save() whose `updated` observers read getChanges()",
                model.to_owned(),
            );
        }
        let (m, target) = self.model_var(var, "save() of a value that isn't a model")?;
        if m.name != model {
            return unsupported("save() of a model of another class", model.to_owned());
        }
        let Some(key) = m.fields.iter().find(|f| f.name == "id" || f.key) else {
            return unsupported("save() of a model without a key", model.to_owned());
        };
        let key_col = quote(&model_column(m, &key.name));
        let key_field = model_field(m, &key.name);
        let mut changed = Vec::new();
        // (column, value, check): the columns written are the ones that changed.
        let mut columns = Vec::new();
        for (name, cmp) in fields {
            let Some(f) = m.fields.iter().find(|f| &f.name == name) else {
                return unsupported("a model field the IR doesn't list", name.clone());
            };
            if f.ty == FieldType::Json && !plain_json(f) {
                return unsupported(JSON_CAST_WRITE, json_cast_evidence(m, f));
            }
            // A date attribute (`Cmp::Time`) compares whole seconds (php.TimeChanged).
            let time = matches!(cmp, Cmp::Time | Cmp::TimeOpt);
            if time
                != matches!(
                    f.ty,
                    FieldType::Timestamp | FieldType::DateTime | FieldType::Date
                )
            {
                return unsupported(
                    "save()'s change check of another type than its attribute's",
                    format!("{name}: {:?} ({cmp:?})", f.ty),
                );
            }
            let json = match cmp {
                Cmp::Eq | Cmp::Bool | Cmp::Time | Cmp::TimeOpt | Cmp::Float | Cmp::FloatText => {
                    false
                }
                Cmp::Json | Cmp::JsonOpt if f.ty == FieldType::Json => true,
                _ => {
                    return unsupported("save()'s change check of a JSON attribute", name.clone());
                }
            };
            let Some(was) = self
                .snapshots
                .get(&(golang::snake(var), name.clone()))
                .cloned()
            else {
                return unsupported(
                    "save() of an attribute set where its original isn't held",
                    name.clone(),
                );
            };
            let cur = format!("{target}.{}", model_field(m, name));
            changed.push(match (time, json, f.nullable) {
                (_, true, true) => format!("php.JSONChangedPtr({cur}, {was})"),
                (_, true, false) => format!("php.JSONChanged({cur}, {was})"),
                (true, _, true) => format!("php.OptTimeChanged({cur}, {was})"),
                (true, _, false) => format!("php.TimeChanged({cur}, {was})"),
                _ if matches!(cmp, Cmp::Float | Cmp::FloatText) => {
                    float_check(*cmp, f.nullable, &cur, &was)
                }
                (false, _, true) => format!("php.PtrChanged({cur}, {was})"),
                (false, _, false) => format!("php.Changed({cur}, {was})"),
            });
            let stored = match (&f.ty, time, f.nullable) {
                (FieldType::F32 | FieldType::F64, _, true) => format!("php.OptFloatParam({cur})"),
                (FieldType::F32 | FieldType::F64, _, false) => format!("php.FloatParam({cur})"),
                (_, true, true) => format!("php.OptDBTime({cur})"),
                (_, true, false) => format!("php.DBTime({cur})"),
                _ => cur,
            };
            let at = quote(&model_column(m, name));
            columns.push((at, stored, changed[changed.len() - 1].clone()));
        }
        if changed.is_empty() {
            return unsupported("save() with no attribute to compare", model.to_owned());
        }
        self.uses("go.laravel.com/db");
        self.uses("app/php");
        self.line(&format!("if {} {{", changed.join(" || ")));
        self.depth += 1;
        let mut touched = None;
        let mut values = Vec::new();
        if let Some(now) = touch {
            let Some(updated) = m.fields.iter().find(|f| f.name == "updated_at") else {
                return unsupported(
                    "save() that touches a model without updated_at",
                    model.to_owned(),
                );
            };
            let (code, ty) = self.expr(now)?;
            let held = self.hold(bare(code));
            let kept = self.stamp(
                &held,
                &ty,
                &format!("{target}.{}", model_field(m, &updated.name)),
            );
            values.push(format!(
                "{}: {kept}",
                quote(&model_column(m, &updated.name))
            ));
            touched = Some((model_field(m, &updated.name), held));
        }
        let rows = self.rows_to_update(m, &values);
        let sets = self.changed_values(values, &columns);
        let t = self.temp();
        self.line(&format!(
            "{t}, err := {rows}.Where({key_col}, \"=\", {target}.{key_field}).Update(r, {sets})"
        ));
        self.line("if err != nil {");
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        self.line(&format!("_ = {t}"));
        if let Some((field, held)) = touched {
            self.line(&format!("{target}.{field} = php.FromDB({held})"));
        }
        self.calls(on_updated)?;
        self.depth -= 1;
        self.line("}");
        Ok(())
    }

    /// `updated_at` as an update writes it: the time `now` holds, or the row's own in the second
    /// it was written in (`php.Stamp`). Laravel Go's model query sets the column when the values
    /// don't.
    fn stamp(&mut self, now: &str, ty: &Ty, attribute: &str) -> String {
        self.uses("app/php");
        let f = if matches!(ty, Ty::Opt(_)) {
            "OptStamp"
        } else {
            "Stamp"
        };
        format!("php.{f}({now}, {attribute})")
    }

    /// The values of an update: `values`, and the ones of `columns` (column, value, check) that
    /// changed. Another request may have written the rest since the model was read.
    fn changed_values(
        &mut self,
        mut values: Vec<String>,
        columns: &[(String, String, String)],
    ) -> String {
        if let [(column, value, _)] = columns {
            // The update runs because this one changed.
            values.insert(0, format!("{column}: {value}"));
            return format!("db.Values{{{}}}", values.join(", "));
        }
        let sets = self.hold(format!("db.Values{{{}}}", values.join(", ")));
        for (column, value, check) in columns {
            self.line(&format!("if {check} {{"));
            self.line(&format!("\t{sets}[{column}] = {value}"));
            self.line("}");
        }
        sets
    }

    /// The query a row's update runs on. Laravel Go's model query sets `updated_at` itself when
    /// the values (`"column": value`) don't: a model PHP doesn't stamp is updated through its
    /// table.
    fn rows_to_update(&mut self, m: &Model, sets: &[String]) -> String {
        let stamp = format!("{}: ", quote("updated_at"));
        let stamped = m.fields.iter().any(|f| {
            model_column(m, &f.name) == "updated_at"
                && matches!(f.ty, FieldType::Timestamp | FieldType::DateTime)
        });
        if stamped && !sets.iter().any(|s| s.starts_with(&stamp)) {
            self.uses("go.laravel.com/db");
            return format!("db.Table({})", quote(&m.table));
        }
        self.uses("go.laravel.com/model");
        self.uses("app/models");
        format!("model.Query[models.{}]()", m.name)
    }

    fn write(&mut self, var: &str, model: &str, sets: &[(String, &'static str, E)]) -> R<()> {
        let m = self.model(model)?;
        if !m.fields.iter().any(|f| f.name == "id" || f.key) {
            return unsupported("a write to a model without a key", model.to_owned());
        }
        match self.lookup(var) {
            Some(Ty::Model(x)) if x == model => {}
            other => {
                return unsupported(
                    "a write to a model variable that may be null",
                    format!("{other:?}"),
                );
            }
        }
        let target = self.go_name(var);
        let key = m
            .fields
            .iter()
            .find(|f| f.name == "id" || f.key)
            .map(|f| model_column(m, &f.name))
            .unwrap_or_else(|| "id".to_owned());
        let mut columns = Vec::new();
        // Keep the original model value for the assignment after the write.
        let mut values = Vec::new();
        // (column, Go field, operator, the amount held, the model's new value)
        let mut arith: Vec<(String, String, &'static str, String, String)> = Vec::new();
        for (f, op, v) in sets {
            let Some(field) = m.fields.iter().find(|x| &x.name == f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            // `!`: a sum the row can't take either is the database's error, as in PHP.
            let (sign, refused) = match op.strip_suffix('!') {
                Some(sign) => (sign, true),
                None => (*op, false),
            };
            if !matches!(sign, "=" | ROW_ONLY | "+=" | "-=" | "+=?" | "-=?") {
                return unsupported("a model write of this operator", format!("{f} {op}"));
            }
            let (code, ty) = self.expr(v)?;
            let held = self.hold(bare(code));
            if matches!(*op, "=" | ROW_ONLY) {
                let time = matches!(
                    field.ty,
                    FieldType::Timestamp | FieldType::DateTime | FieldType::Date
                );
                let bound = self.float_param(held.clone(), &ty);
                columns.push(format!("{}: {bound}", quote(&model_column(m, f))));
                if *op == "=" {
                    values.push((model_field(m, f), held, time));
                }
            } else {
                self.check_tiny(m, f, &target);
                // PHP's model computes its value first, and stops being an integer before the row
                // does; `null + n` is `n`.
                self.uses("app/php");
                let go = model_field(m, f);
                let null = sign.ends_with('?');
                let was = if null {
                    format!("php.Deref({target}.{go})")
                } else {
                    format!("{target}.{go}")
                };
                let sum = if op.starts_with('+') { "Add" } else { "Sub" };
                let new = format!("php.Column{sum}({was}, {held})");
                let new = if refused { new } else { self.hold(new) };
                let new = if null { format!("php.Ptr({new})") } else { new };
                arith.push((model_column(m, f), go, *op, held, new));
            }
        }
        self.uses("go.laravel.com/db");
        self.uses("app/php");
        for (col, _, op, held, _) in &arith {
            let sign = if op.starts_with('-') { "-" } else { "" };
            columns.push(format!(
                "{}: php.Adding({}, {sign}{held})",
                quote(col),
                quote(col)
            ));
        }
        if !columns.is_empty() {
            let rows = self.rows_to_update(m, &columns);
            let t = self.temp();
            self.line(&format!(
                "{t}, err := {rows}.Where({}, \"=\", {target}.ID).Update(r, db.Values{{{}}})",
                quote(&key),
                columns.join(", ")
            ));
            self.line("if err != nil {");
            self.depth += 1;
            self.fail_line("err");
            self.depth -= 1;
            self.line("}");
            self.line(&format!("_ = {t}"));
        }
        for (field, held, time) in &values {
            if *time {
                self.line(&format!("{target}.{field} = php.FromDB({held})"));
            } else {
                self.line(&format!("{target}.{field} = {held}"));
            }
        }
        for (_, field, _, _, new) in &arith {
            self.line(&format!("{target}.{field} = {new}"));
        }
        Ok(())
    }

    fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.out.push('\t');
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn query_closure(&self, model: &str, calls: &str) -> String {
        let head = format!("func(q *model.Builder[models.{model}]) *model.Builder[models.{model}]");
        self.closure(&head, &format!("return q{calls}"))
    }

    /// As in gofmt, keep a single statement on the signature line if both fit in 100 bytes.
    fn closure(&self, head: &str, body: &str) -> String {
        if head.len() + body.len() <= 100 && !body.contains('\n') {
            return format!("{head} {{ {body} }}");
        }
        let tabs = "\t".repeat(self.depth);
        let body = body.replace('\n', "\n\t");
        format!("{head} {{\n{tabs}\t{body}\n{tabs}}}")
    }

    fn temp(&mut self) -> String {
        self.tmp += 1;
        format!("cognate_go{}", self.tmp)
    }

    /// A binary expression in a variable of its own (see the Format arm of `expr`).
    fn hold(&mut self, code: String) -> String {
        let t = self.temp();
        self.line(&format!("{t} := {code}"));
        t
    }

    fn uses(&mut self, path: &str) {
        self.imports.insert(path.to_owned());
    }

    /// A Go type, with the import it needs.
    fn typ(&mut self, ty: &Ty) -> R<String> {
        if let Ty::Record(fqn) = ty {
            record(self.cx.app, fqn)?;
        }
        if let Ty::Opt(inner) = ty
            && let Ty::Record(_) = **inner
        {
            self.typ(inner)?;
        }
        if let Ty::KeyedModels(_) = ty {
            self.uses("app/models");
        }
        let go = go_type(ty)?;
        for (prefix, path) in [
            ("models.", "app/models"),
            ("inputs.", "app/inputs"),
            ("time.", "time"),
            ("web.", "go.laravel.com/web"),
            ("bridgeapp.", "app/bridgeapp"),
            ("services.", "app/services"),
            ("php.", "app/php"),
        ] {
            if go.trim_start_matches(['*', '[', ']']).starts_with(prefix) {
                self.uses(path);
            }
        }
        Ok(go)
    }

    fn push_scope(&mut self, scope: BTreeMap<String, Ty>) {
        self.scopes.push(scope);
        self.aliases.push(BTreeMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.aliases.pop();
    }

    /// A variable's Go name: the one it was declared under (`local` of the name the body
    /// first gave it), or the one it was narrowed into.
    fn go_name(&self, name: &str) -> String {
        let key = golang::snake(name);
        self.aliases
            .iter()
            .rev()
            .find_map(|a| a.get(&key).cloned())
            .unwrap_or_else(|| local(name))
    }

    /// A variable's type. Cognate's IR names one variable both as PHP wrote it (`apiKey`) and as
    /// its Rust identifier (`api_key`), which its Rust target makes the same name
    /// (`names::ident`): scopes are keyed by that snake_case form.
    fn lookup(&self, name: &str) -> Option<&Ty> {
        let key = golang::snake(name);
        self.scopes.iter().rev().find_map(|s| s.get(&key))
    }

    fn declare(&mut self, name: &str, ty: Ty) {
        let key = golang::snake(name);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(key.clone(), ty);
        }
        if let Some(aliases) = self.aliases.last_mut() {
            aliases.insert(key, local(name));
        }
    }

    /// `let Some(x) = x` narrowed into `go`, a Go variable of its own.
    fn narrow(&mut self, name: &str, ty: Ty, go: String) {
        let key = golang::snake(name);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(key.clone(), ty);
        }
        if let Some(aliases) = self.aliases.last_mut() {
            aliases.insert(key, go);
        }
    }

    fn tiny_slot(&mut self, m: &Model, field: &str) -> Option<String> {
        let f = m.fields.iter().find(|f| f.name == field)?;
        let slot = super::models::tiny_slot(self.cx.app, m, f)?;
        // MySQL holds a whole number in the column, whatever it is: every one reads.
        if self.cx.app.driver == cognate_gen::ir::Driver::Sqlite {
            self.tiny
                .get_or_insert_with(|| format!("{}.{}", m.table, model_column(m, field)));
        }
        Some(slot)
    }

    fn tiny_json(&mut self, ty: &Ty) {
        if self.tiny.is_none()
            && let Ty::Model(name) | Ty::Models(name) | Ty::OptModel(name) = ty
            && let Ok(m) = self.model(name)
        {
            for f in m.fields.iter().filter(|f| !f.hidden) {
                if self.tiny_slot(m, &f.name).is_some() {
                    break;
                }
            }
        }
    }

    fn check_tiny(&mut self, m: &Model, field: &str, base: &str) {
        if let Some(slot) = self.tiny_slot(m, field) {
            self.line(&format!("if err := {base}.{slot}.Check(); err != nil {{"));
            self.depth += 1;
            self.fail_line("err");
            self.depth -= 1;
            self.line("}");
        }
    }

    fn model(&self, name: &str) -> R<&'c Model> {
        match self.cx.app.models.iter().find(|m| m.name == name) {
            // toArray() shows every attribute but the hidden ones (models.rs PHPArray):
            // a JSON column of another cast than `array` or `json` would show php.JSONColumn
            // of the stored text where PHP shows its own cast's value.
            Some(m) => match m
                .fields
                .iter()
                .find(|f| f.ty == FieldType::Json && !f.hidden && !plain_json(f))
            {
                Some(f) => unsupported(JSON_CAST_SHOWN, json_cast_evidence(m, f)),
                None => Ok(m),
            },
            None => unsupported("a model the IR doesn't list", name.to_owned()),
        }
    }

    /// `x, err := call` and the error check.
    fn fallible(&mut self, call: String) -> String {
        let t = self.temp();
        self.line(&format!("{t}, err := {call}"));
        self.line(if self.only_stops {
            "if err = php.OnlyStops(err); err != nil {"
        } else {
            "if err != nil {"
        });
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        t
    }

    fn translated(&mut self, t: &cognate_gen::body::Translated) -> R<String> {
        if !runtime_gaps_rendered(&t.runtime_gaps) {
            return unsupported(
                "a body that fails closed on some paths (runtime gaps)",
                t.runtime_gaps
                    .iter()
                    .map(|g| g.construct.clone())
                    .collect::<Vec<_>>()
                    .join("; "),
            );
        }
        // PHP binds the route's models (SubstituteBindings) and coerces the `int` parameters at
        // the action's call before the action validates its input: the leading bindings and
        // coercions first, then the validated input, then the rest.
        let binds = t.bindings();
        for p in t
            .params
            .iter()
            .filter(|p| !matches!(p, HParam::Valid { .. }))
        {
            self.param(p)?;
        }
        self.stmts(&t.stmts[..binds])?;
        for p in t
            .params
            .iter()
            .filter(|p| matches!(p, HParam::Valid { .. }))
        {
            self.param(p)?;
        }
        self.stmts(&t.stmts[binds..])?;
        if !terminates(&t.stmts) {
            self.uses("app/php");
            // A controller that returns nothing answers an empty 200 in PHP.
            self.line("return php.HTMLResponse(\"\", 200)");
        }
        Ok(std::mem::take(&mut self.out))
    }

    fn param(&mut self, p: &HParam) -> R<()> {
        match p {
            HParam::Params(list) => {
                for (i, (var, ty, absent)) in list.iter().enumerate() {
                    let Some(var) = var else { continue };
                    let v = local(var);
                    // Laravel Go gives an optional URI parameter the request leaves out as "".
                    if let Absent::NotHere(why) = absent {
                        self.uses("app/php");
                        self.line(&format!("if params[{i}] == \"\" {{"));
                        self.depth += 1;
                        self.fail_line(&format!(
                            "php.NotTranslatedHere({})",
                            quote(&format!("the request without the route parameter: {why}"))
                        ));
                        self.depth -= 1;
                        self.line("}");
                    }
                    match (ty, absent) {
                        (Ty::Str, Absent::Text(text)) => {
                            self.line(&format!("{v} := params[{i}]"));
                            self.line(&format!("if {v} == \"\" {{"));
                            self.depth += 1;
                            self.line(&format!("{v} = {}", quote(text)));
                            self.depth -= 1;
                            self.line("}");
                        }
                        (Ty::Str, _) => {
                            self.line(&format!("{v} := params[{i}]"));
                        }
                        (Ty::Opt(inner), Absent::Null) if **inner == Ty::Str => {
                            self.uses("app/php");
                            self.line(&format!("var {v} *string"));
                            self.line(&format!("if params[{i}] != \"\" {{"));
                            self.depth += 1;
                            self.line(&format!("{v} = php.Ptr(params[{i}])"));
                            self.depth -= 1;
                            self.line("}");
                        }
                        (other, _) => {
                            return unsupported(
                                "a route parameter of this type",
                                format!("{other:?}"),
                            );
                        }
                    }
                    self.line(&format!("_ = {v}"));
                    self.declare(var, ty.clone());
                }
                Ok(())
            }
            HParam::Valid { var, input, .. } => {
                if !self.cx.inputs.contains(input) {
                    return unsupported(
                        "a validated input the target didn't render",
                        input.clone(),
                    );
                }
                self.uses("app/inputs");
                let v = local(var);
                self.line(&format!("{v}, err := inputs.Validate{input}(r)"));
                self.line("if err != nil {");
                self.depth += 1;
                self.fail_line("err");
                self.depth -= 1;
                self.line("}");
                self.line(&format!("_ = {v}"));
                self.declare(var, Ty::Input(input.clone()));
                Ok(())
            }
            // Laravel Go's guard is the request's (`auth.Login(r, ..)`).
            HParam::Request { .. } | HParam::Guard { .. } => Ok(()),
            // The request's locale lives in its context (php.Localized, php.Locale).
            HParam::Locale { .. } => Ok(()),
        }
    }

    /// The app's own session guard (Cognate's body_login.rs), with php/login.go.
    fn login(&mut self, l: &LoginE) -> R<(String, Ty)> {
        let nothing = || ("nil".to_owned(), Ty::Null);
        match l {
            LoginE::User {
                via: Via::Session,
                model,
                asks: true,
            } => {
                self.model(model)?;
                self.uses("app/models");
                self.uses("app/php");
                let t = self.temp();
                self.line(&format!("{t} := php.User[models.{model}](r)"));
                Ok((t, Ty::OptModel(model.clone())))
            }
            LoginE::User { model, .. } => {
                self.model(model)?;
                self.uses("app/models");
                self.uses("go.laravel.com/auth");
                let t = self.temp();
                self.line(&format!("{t} := auth.User[models.{model}](r)"));
                Ok((t, Ty::OptModel(model.clone())))
            }
            LoginE::IssueToken { user, name } => {
                let Some(tokens) = &self.cx.app.tokens else {
                    return unsupported("->createToken()", "without the app's tokens");
                };
                let (user, ty) = self.expr(user)?;
                let Ty::Model(model) = &ty else {
                    return unsupported("->createToken()", format!("{ty:?}"));
                };
                let key = model_field(self.model(model)?, &tokens.key.0);
                let (name, _) = self.expr(name)?;
                self.uses("app/php");
                let t = self.fallible(format!(
                    "php.IssueToken(r, {}, {user}.{key}, {})",
                    quote(&tokens.morph),
                    bare(name)
                ));
                Ok((t, Ty::Str))
            }
            LoginE::ForgetToken => {
                self.uses("app/php");
                self.fails("php.ForgetToken(r)");
                Ok(nothing())
            }
            LoginE::Attempt {
                model,
                login,
                password,
                remember,
            } => {
                self.model(model)?;
                self.uses("app/models");
                self.uses("app/php");
                let login = self.json_value(login)?;
                let password = self.json_value(password)?;
                let (remember, ty) = self.expr(remember)?;
                let remember = self.as_bool(remember, &ty);
                let t = self.fallible(format!(
                    "php.Attempt[models.{model}](r, {login}, {password}, {})",
                    bare(remember)
                ));
                Ok((t, Ty::Bool))
            }
            LoginE::Login {
                model,
                user,
                remember,
            } => {
                self.model(model)?;
                self.uses("app/php");
                let (user, _) = self.expr(user)?;
                let (remember, ty) = self.expr(remember)?;
                let remember = self.as_bool(remember, &ty);
                self.fails(&format!("php.Login(r, {}, {})", bare(user), bare(remember)));
                Ok(nothing())
            }
            LoginE::May { user, var, allowed } => {
                let (user, ty) = self.expr(user)?;
                let Ty::OptModel(model) = ty else {
                    return unsupported("a guest's question", format!("{ty:?}"));
                };
                let t = self.temp();
                self.line(&format!("{t} := false"));
                self.line(&format!("if {user} != nil {{"));
                self.depth += 1;
                self.line(&format!("{} := *{user}", local(var)));
                self.declare(var, Ty::Model(model));
                let (allowed, ty) = self.expr(allowed)?;
                let allowed = self.as_bool(allowed, &ty);
                self.line(&format!("{t} = {}", bare(allowed)));
                self.depth -= 1;
                self.line("}");
                Ok((t, Ty::Bool))
            }
            LoginE::Logout { model } => {
                self.model(model)?;
                self.uses("app/models");
                self.uses("app/php");
                self.fails(&format!("php.Logout[models.{model}](r)"));
                Ok(nothing())
            }
            LoginE::Session(op) => {
                self.line(&format!("r.Session().{}()", pascal(op)));
                Ok(nothing())
            }
        }
    }

    /// A call that gives only an error: the handler ends with it.
    fn fails(&mut self, call: &str) {
        self.line(&format!("if err := {call}; err != nil {{"));
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
    }

    fn stmts(&mut self, stmts: &[S]) -> R<()> {
        for s in stmts {
            // With `--all-gaps`, a statement it can't render leaves the body as it was before it
            // (its lines, depth and scopes) and the body goes on, for the report.
            let (out, depth, scopes, aliases) = (
                self.out.len(),
                self.depth,
                self.scopes.len(),
                self.aliases.len(),
            );
            if let Err(e) = self.stmt(s) {
                if !self.all_gaps {
                    return Err(e);
                }
                self.out.truncate(out);
                self.depth = depth;
                self.scopes.truncate(scopes);
                self.aliases.truncate(aliases);
                self.passed.push(e);
                continue;
            }
            // Only a successfully rendered statement can require a PHP adapter.
            // A later failure discards the whole body's calls along with its code.
            if let S::PackageCall {
                service, method, ..
            } = s
            {
                self.adapters.push((service.clone(), method.clone()));
            }
            // the app-fn-tenant fix: a call that may start a tenant, anywhere in a statement other than as its
            // whole value, can't carry the tenant to the code after it. Cognate's typed walk counts
            // such calls at any depth of the statement (`body::walk::tenant_calls`).
            let calls = walk::tenant_calls(std::slice::from_ref(s));
            if calls != 0 && (calls != 1 || !Self::tenant_call_stmt(s)) {
                return unsupported(
                    TENANT_CALL,
                    "the call isn't the whole value of its statement",
                );
            }
            // The rest of the request ran in the tenant (Cognate's `return in_tenant(..)`):
            // what follows never runs.
            let tenant_body = match s {
                S::InTenant { body, .. } => Some(body),
                S::App(a) => match &**a {
                    AppS::InTenant { body, .. } => Some(body),
                    _ => None,
                },
                _ => None,
            };
            if tenant_body.is_some_and(|b| terminates(b)) {
                break;
            }
        }
        Ok(())
    }

    /// Whether the variable was declared before the innermost loop around this statement.
    fn outside_loop(&self, name: &str) -> bool {
        let key = golang::snake(name);
        let from = self.scopes.iter().rposition(|s| s.contains_key(&key));
        matches!((from, self.loops.last()), (Some(at), Some(start)) if at < *start)
    }

    /// A loop's body, in scopes of its own.
    fn loop_body(&mut self, scope: BTreeMap<String, Ty>, body: &[S]) -> R<()> {
        self.loops.push(self.scopes.len());
        self.push_scope(scope);
        let result = self.stmts(body);
        self.pop_scope();
        self.loops.pop();
        result
    }

    /// `while (cond) { .. }`, which a `for` is too (its first part before it, its step at the end
    /// of the body and before each `continue`). A condition with steps of its own (a sum, a
    /// query) runs them at the head of every turn.
    fn while_loop(&mut self, cond: &E, body: &[S]) -> R<()> {
        let head = self.out.len();
        self.depth += 1;
        self.loops.push(self.scopes.len());
        let (code, ty) = self.expr(cond)?;
        self.loops.pop();
        self.depth -= 1;
        if ty != Ty::Bool {
            return unsupported("a loop whose condition isn't a boolean", format!("{ty:?}"));
        }
        let code = bare(code);
        if self.out.len() == head {
            self.line(&format!("for {code} {{"));
        } else {
            let steps = self.out.split_off(head);
            self.line("for {");
            self.out.push_str(&steps);
            self.depth += 1;
            self.line(&format!("if !({code}) {{"));
            self.line("\tbreak");
            self.line("}");
            self.depth -= 1;
        }
        self.depth += 1;
        let result = self.loop_body(BTreeMap::new(), body);
        self.depth -= 1;
        result?;
        self.line("}");
        Ok(())
    }

    /// `foreach ($array as $key => $value)` over an array value: its entries as they are when the
    /// loop starts, in order.
    fn foreach_array(&mut self, key: Option<&str>, value: &str, iter: &E, body: &[S]) -> R<()> {
        let (code, ty) = self.expr(iter)?;
        if ty != Ty::Json {
            return unsupported("a foreach over this kind of value", format!("{ty:?}"));
        }
        // PHP's variables are the function's: after the loop they hold its last entry.
        for name in key.into_iter().chain([value]) {
            if self.lookup(name).is_some() {
                return unsupported(
                    "a foreach whose variable the body has before it",
                    name.to_owned(),
                );
            }
        }
        self.uses("app/php");
        let entries = self.fallible(format!("php.ForeachEntries({})", bare(code)));
        let entry = self.temp();
        self.line(&format!("for _, {entry} := range {entries} {{"));
        self.depth += 1;
        self.loops.push(self.scopes.len());
        self.push_scope(BTreeMap::new());
        for (name, part) in key
            .map(|k| (k, "Key"))
            .into_iter()
            .chain([(value, "Value")])
        {
            let v = local(name);
            self.line(&format!("{v} := {entry}.{part}"));
            self.line(&format!("_ = {v}"));
            self.declare(name, Ty::Json);
        }
        let result = self.stmts(body);
        self.pop_scope();
        self.loops.pop();
        self.depth -= 1;
        result?;
        self.line("}");
        Ok(())
    }

    fn block(&mut self, stmts: &[S]) -> R<()> {
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        let result = self.stmts(stmts);
        self.pop_scope();
        self.depth -= 1;
        result
    }

    fn stmt(&mut self, s: &S) -> R<()> {
        match s {
            S::Let { name, value, .. } | S::Assign { name, value } => {
                let (code, ty) = self.expr(value)?;
                let v = self.go_name(name);
                let code = bare(code);
                let shadows = matches!(s, S::Let { .. })
                    && !matches!(ty, Ty::Null)
                    && self.lookup(name).is_some_and(|old| *old != ty);
                if shadows && self.outside_loop(name) {
                    // The next turn would read the variable from before the loop.
                    return unsupported(
                        "a loop that gives a variable from before it another type",
                        name.clone(),
                    );
                }
                if shadows {
                    // Cognate's `let` of a variable that holds a value of another type now
                    // (`$locale = $locale ?? app()->getLocale()`: ?string, then string) is a
                    // new binding, as Rust's `let` shadows: a Go variable of its own, in scope
                    // where the `let` is.
                    let t = self.temp();
                    if typed_literal_needed(&ty) {
                        let go = self.typ(&ty)?;
                        self.line(&format!("var {t} {go} = {code}"));
                    } else {
                        self.line(&format!("{t} := {code}"));
                    }
                    self.line(&format!("_ = {t}"));
                    self.narrow(name, ty, t);
                } else if self.lookup(name).is_some() {
                    self.line(&format!("{v} = {code}"));
                } else {
                    if matches!(ty, Ty::Null) {
                        return unsupported("a variable that starts as null", name.clone());
                    }
                    if typed_literal_needed(&ty) {
                        let t = self.typ(&ty)?;
                        self.line(&format!("var {v} {t} = {code}"));
                    } else {
                        self.line(&format!("{v} := {code}"));
                    }
                    self.line(&format!("_ = {v}"));
                    self.declare(name, ty);
                }
            }
            S::If {
                branches,
                otherwise,
            } => {
                self.if_chain(branches, otherwise.as_deref(), 0)?;
            }
            S::ForEach { var, iter, body } => {
                let (code, ty) = self.expr(iter)?;
                let item = match &ty {
                    Ty::Models(m) => Ty::Model(m.clone()),
                    other => {
                        return unsupported(
                            "a foreach over this kind of value",
                            format!("{other:?}"),
                        );
                    }
                };
                let v = local(var);
                self.line(&format!("for _, {v} := range {code} {{"));
                self.depth += 1;
                self.line(&format!("_ = {v}"));
                self.depth -= 1;
                self.loops.push(self.scopes.len());
                self.push_scope(BTreeMap::new());
                self.declare(var, item);
                self.depth += 1;
                let result = self.stmts(body);
                self.depth -= 1;
                self.pop_scope();
                self.loops.pop();
                result?;
                self.line("}");
            }
            // `return;` of a job, and its end.
            S::ReturnUnit if self.job.is_some() => match &self.mode {
                Mode::Function { zero: None } => self.line("return nil"),
                _ => return unsupported("a job's return inside a callback", ""),
            },
            S::Return(e) => {
                if self.responds() {
                    let code = self.response(e)?;
                    self.line(&format!("return {code}"));
                } else if self.fn_response {
                    // An app function that returns a response (the rest of its body in a tenant
                    // ends with one).
                    let code = self.response(e)?;
                    let line = self.ret(&format!("{code}, nil"));
                    self.line(&line);
                } else {
                    return unsupported("a response returned from an app function", describe_e(e));
                }
            }
            S::Abort(code) => {
                self.uses("app/php");
                if self.responds() {
                    self.line(&format!("return php.Abort({code}, \"\")"));
                } else {
                    self.fail_line(&format!("php.HTTP({code}, \"\")"));
                }
            }
            S::AbortWith(code, message) => {
                let m = self.text(message)?;
                self.uses("app/php");
                if self.responds() {
                    self.line(&format!("return php.Abort({code}, {m})"));
                } else {
                    self.fail_line(&format!("php.HTTP({code}, {})", bare(m)));
                }
            }
            S::Expr(e) => {
                let (code, _) = self.expr(e)?;
                // A temporary a lifted step declared must be used too.
                if !is_plain_name(&code) || code.starts_with("cognate_go") {
                    self.line(&format!("_ = {}", bare(code)));
                }
            }
            S::LetSome {
                name,
                value,
                truthy_text,
                otherwise,
                ..
            } => {
                let (code, ty) = self.expr(value)?;
                let inner = match &ty {
                    Ty::OptModel(m) => Ty::Model(m.clone()),
                    Ty::Opt(inner) => (**inner).clone(),
                    other => {
                        return unsupported(
                            "`if (! $x)` on a value that isn't optional",
                            format!("{other:?}"),
                        );
                    }
                };
                let t = if is_plain_name(&code) {
                    code
                } else {
                    let t = self.temp();
                    self.line(&format!("{t} := {code}"));
                    t
                };
                if *truthy_text && inner == Ty::Str {
                    self.uses("app/php");
                    self.line(&format!("if {t} == nil || !php.Truthy(*{t}) {{"));
                } else {
                    self.line(&format!("if {t} == nil {{"));
                }
                self.block(otherwise)?;
                self.line("}");
                let v = self.go_name(name);
                let value = deref(&t, &inner);
                if self.lookup(name) == Some(&inner) {
                    if value != v {
                        self.line(&format!("{v} = {value}"));
                    }
                } else if self.lookup(name).is_some() {
                    // `let Some(x) = x`: the narrowed value under a name of its own.
                    let alias = self.temp();
                    self.line(&format!("{alias} := {value}"));
                    self.line(&format!("_ = {alias}"));
                    self.narrow(name, inner, alias);
                } else {
                    self.line(&format!("{v} := {value}"));
                    self.line(&format!("_ = {v}"));
                    self.declare(name, inner);
                }
            }
            S::SetLocale(e) => self.set_locale(e)?,
            S::NotTranslated(from) => {
                self.uses("app/php");
                if self.responds() {
                    self.line("return php.NotTranslated()");
                } else {
                    // Its callers stop where it stops: 501, as a handler's guard prefix.
                    self.fail_line(&format!(
                        "php.NotTranslatedHere({})",
                        quote(&format!(
                            "the rest of the body, from {from}, isn't translated (see cognate/report.json)"
                        ))
                    ));
                }
            }
            S::Next => {
                self.in_middleware("`$next($request)`")?;
                self.line("return next(r)");
            }
            S::NextInto { var, kept, .. } => {
                self.in_middleware("`$response = $next($request)`")?;
                if *kept && self.cx.app.driver == cognate_gen::ir::Driver::Sqlite {
                    return unsupported(
                        "a tenant kept around `$next` on SQLite",
                        "stancl/tenancy's PostgreSQL schemas and MySQL databases only",
                    );
                }
                if *kept {
                    // stancl keeps the tenant the request initialized for the rest of PHP's
                    // request: the middleware runs on in it after `$next`.
                    self.uses("app/bridgeapp");
                    self.line("r = bridgeapp.KeepTenant(r)");
                }
                let v = self.go_name(var);
                if self.lookup(var).is_some() {
                    self.line(&format!("{v} = next(r)"));
                } else {
                    self.line(&format!("{v} := next(r)"));
                    self.line(&format!("_ = {v}"));
                    self.declare(var, Ty::Response);
                }
                if *kept {
                    self.line("r = bridgeapp.ResumeTenant(r)");
                }
            }
            S::SetHeader {
                var,
                name,
                value,
                replace,
            } => {
                self.in_middleware("`$response->headers->set()`")?;
                let t = self.text(value)?;
                self.uses("app/php");
                let line = format!(
                    "if err := php.SetHeader({}, {}, {}, {replace}); err != nil {{",
                    self.go_name(var),
                    quote(name),
                    bare(t)
                );
                self.line(&line);
                self.depth += 1;
                self.fail_line("err");
                self.depth -= 1;
                self.line("}");
            }
            S::RemoveHeader { var, name } => {
                self.in_middleware("`$response->headers->remove()`")?;
                self.uses("app/php");
                let line = format!("php.RemoveHeader({}, {})", self.go_name(var), quote(name));
                self.line(&line);
            }
            S::ReturnNextResponse(var) => {
                self.in_middleware("`return $response`")?;
                let line = format!("return {}", self.go_name(var));
                self.line(&line);
            }
            S::SetAttribute(name, value, ty) => {
                if !self.responds() {
                    return unsupported("`$request->attributes->set()` in an app function", "");
                }
                let code = match ty {
                    Ty::Model(_) => {
                        let (code, vt) = self.expr(value)?;
                        if &vt != ty {
                            return unsupported(
                                "an attribute set from a value of another type",
                                format!("{vt:?}"),
                            );
                        }
                        bare(code)
                    }
                    Ty::Json => bare(self.json_value(value)?),
                    _ => bare(self.text(value)?),
                };
                self.uses("app/php");
                self.line(&format!("r = php.SetAttribute(r, {}, {code})", quote(name)));
            }
            S::InTenant { tenant, body } => {
                if !self.responds() && !self.fn_top {
                    // In a closure other than a tenant's `run()` callback (a transaction's,
                    // central()'s, a collection's, a `try` block): stancl keeps the tenant after
                    // it, where the closure's request stays inside (the app-fn-tenant fix makes it a gap too).
                    return unsupported(
                        "`tenancy()->initialize()` in a callback or a `try` block",
                        "",
                    );
                }
                if self.cx.app.driver == cognate_gen::ir::Driver::Sqlite {
                    return unsupported(
                        "`tenancy()->initialize()` on SQLite",
                        "stancl/tenancy's PostgreSQL schemas and MySQL databases only",
                    );
                }
                let (code, ty) = self.expr(tenant)?;
                let Ty::Model(m) = &ty else {
                    return unsupported(
                        "`tenancy()->initialize()` of a value that isn't a model",
                        format!("{ty:?}"),
                    );
                };
                let key_type = self
                    .model(m)?
                    .fields
                    .iter()
                    .find(|f| f.name == "id" || f.key)
                    .map(|f| f.ty.clone());
                let key = match key_type {
                    Some(FieldType::Text | FieldType::Uuid) => format!("{}.ID", bare(code)),
                    Some(FieldType::I16 | FieldType::I32 | FieldType::I64) => {
                        self.uses("app/php");
                        format!("php.Str({}.ID)", bare(code))
                    }
                    other => {
                        return unsupported(
                            "a tenant whose key isn't text or an integer",
                            format!("{other:?}"),
                        );
                    }
                };
                self.uses("app/bridgeapp");
                // tenancy()->initialize(): the PHP app resolves the tenant (bridge
                // tenant_context); the rest of the request runs on its schema.
                let t = self.fallible(format!("bridgeapp.InTenant(r, {key})"));
                self.line(&format!("r = {t}"));
                // An app function returns this request to its caller (FnSig::tenant).
                self.tenant = true;
                let outer = std::mem::replace(&mut self.after_init, true);
                self.stmts(body)?;
                self.after_init = outer;
            }
            S::Update {
                var, fields, model, ..
            } => self.update(var, fields, model.as_deref())?,
            S::Island { binds, muts, block } => self.island_stmts(binds, muts, block)?,
            S::App(a) => match &**a {
                AppS::Effect(e) => {
                    let (code, _) = self.expr(e)?;
                    if (!is_plain_name(&code) || code.starts_with("cognate_go")) && code != "nil" {
                        self.line(&format!("_ = {}", bare(code)));
                    }
                }
                AppS::ReturnResponse(e) => {
                    let code = self.response(e)?;
                    match &self.mode {
                        Mode::Handler | Mode::Middleware => self.line(&format!("return {code}")),
                        Mode::Function { zero: Some(_) } => {
                            let line = self.ret(&format!("{code}, nil"));
                            self.line(&line)
                        }
                        Mode::Function { zero: None } => {
                            return unsupported(
                                "a response from a function that returns nothing",
                                "",
                            );
                        }
                    }
                }
                AppS::Return(e) => {
                    let Mode::Function { zero: Some(_) } = self.mode else {
                        return unsupported(
                            "a value returned outside an app function",
                            describe_e(e),
                        );
                    };
                    let (code, _) = self.expr(e)?;
                    let line = self.ret(&format!("{}, nil", bare(code)));
                    self.line(&line);
                }
                AppS::ReturnVoid => match &self.mode {
                    Mode::Function { zero: None } => {
                        let line = self.ret("nil");
                        self.line(&line);
                    }
                    Mode::Function { zero: Some(z) } => {
                        let line = self.ret(&format!("{z}, nil"));
                        self.line(&line);
                    }
                    Mode::Handler => {
                        self.uses("app/php");
                        self.line("return php.HTMLResponse(\"\", 200)");
                    }
                    Mode::Middleware => {
                        return unsupported("a middleware that returns nothing", "");
                    }
                },
                AppS::MergeInput(e) => {
                    self.uses("app/php");
                    self.reads_input = true;
                    let (values, _) = self.expr(e)?;
                    self.line(&format!("r = php.MergeInput(r, {values})"));
                }
                AppS::SetRequestLocale(e) => self.set_locale(e)?,
                AppS::Try(t) => self.try_stmt(t)?,
                AppS::JsonSet { var, keys, value } => {
                    if self.lookup(var) != Some(&Ty::Json) {
                        return unsupported("an array write to a non-array variable", var.clone());
                    }
                    let target = self.go_name(var);
                    let mut path = Vec::new();
                    for key in keys {
                        path.push(match key {
                            Some(k) => format!("phprt.FromJSON({})", self.json_value(k)?),
                            None => "phprt.AppendKey".to_owned(),
                        });
                    }
                    let path = path.join(", ");
                    let value = self.json_value(value)?;
                    let t = self.array_operation(format!(
                        "phprt.SetPath(phprt.FromJSON({target}), []phprt.Value{{{path}}}, phprt.FromJSON({value}))"
                    ));
                    self.line(&format!("{target} = {t}"));
                }
                AppS::MustSome { var, method, body } => {
                    // Guard the call, then write through the original pointer, not a copy.
                    let Some(Ty::OptModel(model)) = self.lookup(var).cloned() else {
                        return unsupported(
                            "a guarded write without an optional model",
                            var.clone(),
                        );
                    };
                    let ptr = self.go_name(var);
                    self.uses("app/php");
                    self.line(&format!(
                        "if _, err := php.MustSome({ptr}, {}); err != nil {{",
                        quote(method)
                    ));
                    self.depth += 1;
                    self.fail_line("err");
                    self.depth -= 1;
                    self.line("}");
                    self.push_scope(BTreeMap::new());
                    self.narrow(var, Ty::Model(model), format!("(*{ptr})"));
                    let result = self.stmts(body);
                    self.pop_scope();
                    result?;
                }
                AppS::Write { var, model, sets } => self.write(var, model, sets)?,
                AppS::Fill {
                    var,
                    model,
                    sets,
                    touch,
                    on_updated,
                    changes,
                    sent,
                    quiet: _,
                } => {
                    if changes.is_some() {
                        return unsupported(
                            "getChanges() in an observer of update()",
                            model.clone(),
                        );
                    }
                    let start = self.out.len();
                    self.fill(var, model, sets, sent, touch.as_ref(), on_updated)?;
                    // A write PHP may make again doesn't keep the request from it (php/touched.go).
                    let untraced = self.cx.app.bridge.untraced.writes();
                    let write = cognate_gen::untraced::clock_write(s);
                    if let Some(write) = write.filter(|w| untraced.contains(w)) {
                        let name = quote(&cognate_gen::untraced::named(&write));
                        let code = self.out.split_off(start);
                        let marked = format!(".Update(php.Unmarked(r, {name}), ");
                        self.out.push_str(&code.replace(".Update(r, ", &marked));
                    }
                }
                AppS::Snapshot { var, field } => self.snapshot(var, field)?,
                AppS::SetField {
                    var,
                    field,
                    op,
                    value,
                } => self.set_field(var, field, op, value)?,
                AppS::Save {
                    var,
                    model,
                    fields,
                    touch,
                    on_updated,
                    changes,
                } => self.save(
                    var,
                    model,
                    fields,
                    touch.as_ref(),
                    on_updated,
                    changes.is_some(),
                )?,
                AppS::Refresh { var, model, class } => self.refresh(var, model, class)?,
                // tenancy()->initialize() where the app-level rules translate it: as the
                // middleware's (the rest of the body runs in the tenant).
                AppS::InTenant { tenant, body } => self.stmt(&S::InTenant {
                    tenant: tenant.clone(),
                    body: body.clone(),
                })?,
                // `throw $e`: the exception ends the body (a handler fails with it, a function
                // returns it).
                AppS::Throw(e) => {
                    let (code, ty) = self.expr(e)?;
                    if !matches!(ty, Ty::Exc(_)) {
                        return unsupported(
                            "`throw` of a value that isn't an exception",
                            format!("{ty:?}"),
                        );
                    }
                    self.fail_line(&bare(code));
                }
                AppS::Transaction {
                    bind,
                    assign,
                    ret,
                    body,
                    falls_through,
                    tenant,
                    ..
                } => match tenant {
                    None => {
                        self.transaction(bind.as_deref(), *assign, ret, body, *falls_through)?
                    }
                    Some(t) => {
                        self.scoped(t, bind.as_deref(), *assign, ret, body, *falls_through)?
                    }
                },
                // `$x = Model::create(..)` / `firstOrCreate(..)` / a query, where the body reads
                // `$x->wasRecentlyCreated` (Cognate's `cognate_created_<x>`): true after a create,
                // the upsert's own flag, none for a query (the IR reads it as false).
                AppS::LetCreated { name, value, .. } => {
                    if self.lookup(name).is_some() {
                        return unsupported(
                            "wasRecentlyCreated of a variable bound twice",
                            name.clone(),
                        );
                    }
                    let flag = format!("cognate_created_{}", cognate_gen::names::ident(name));
                    let (code, ty, created) = match value {
                        E::App(a) => match &**a {
                            AppE::Upsert(u) => {
                                let (m, c) = self.upsert(u)?;
                                (m, Ty::Model(u.model.clone()), Some(c))
                            }
                            AppE::Create { .. } => {
                                let (code, ty) = self.expr(value)?;
                                (code, ty, Some("true".to_owned()))
                            }
                            _ => {
                                let (code, ty) = self.expr(value)?;
                                (code, ty, None)
                            }
                        },
                        _ => {
                            let (code, ty) = self.expr(value)?;
                            (code, ty, None)
                        }
                    };
                    let v = local(name);
                    self.line(&format!("{v} := {}", bare(code)));
                    self.line(&format!("_ = {v}"));
                    self.declare(name, ty);
                    if let Some(c) = created {
                        let f = local(&flag);
                        self.line(&format!("{f} := {c}"));
                        self.line(&format!("_ = {f}"));
                        self.declare(&flag, Ty::Bool);
                    }
                }
                AppS::Declare { name, ty, .. } => {
                    let go = self.typ(ty)?;
                    let v = local(name);
                    self.line(&format!("var {v} {go}"));
                    self.line(&format!("_ = {v}"));
                    self.declare(name, ty.clone());
                }
                AppS::Dispatch {
                    path,
                    fields,
                    after_commit,
                    connection,
                    queue,
                    site,
                    tenant: _,
                } => self.dispatch(
                    path,
                    fields,
                    &JobSend {
                        after_commit: *after_commit,
                        connection: connection.as_deref(),
                        queue: queue.as_deref(),
                        site,
                    },
                )?,
                AppS::While { cond, body } => self.while_loop(cond, body)?,
                AppS::ForEachJson(f) => {
                    self.foreach_array(f.key.as_deref(), &f.value, &f.iter, &f.body)?
                }
                other => {
                    return unsupported(
                        "an app-level statement (body_app)",
                        format!("AppS::{}", describe_dbg(other)),
                    );
                }
            },
            // The IR's jumps are of the innermost loop, which is a Go `for` here.
            S::Worker(w)
                if !self.loops.is_empty() && matches!(**w, WorkerS::Break | WorkerS::Continue) =>
            {
                self.line(match **w {
                    WorkerS::Break => "break",
                    _ => "continue",
                });
            }
            S::Worker(_) => {
                return unsupported("a console or File statement (body_worker)", describe_s(s));
            }
            // A write to the PHP app's session (Cognate's body_session.rs): queued on the
            // handler's `cognate_goSession` in PHP's order and sent once with its response
            // (bridgeapp.SessionWrites.Finish), as PHP's StartSession saves the session once
            // after the action.
            S::SessionWrite(w) => {
                use cognate_gen::body::session::SessionOp;
                if !matches!(self.mode, Mode::Handler) {
                    return unsupported(
                        "a session write outside a handler's own statements",
                        w.location.clone(),
                    );
                }
                self.session = true;
                self.uses("app/bridgeapp");
                self.line(&format!("// {} ({})", w.construct, w.location));
                for op in &w.ops {
                    let line = match op {
                        SessionOp::Put { key, value } => {
                            let v = self.json_value(value)?;
                            self.line(&format!(
                                "if err := cognate_goSession.Put({}, {v}); err != nil {{",
                                quote(key)
                            ));
                            self.depth += 1;
                            self.fail_line("err");
                            self.depth -= 1;
                            self.line("}");
                            continue;
                        }
                        SessionOp::Forget(keys) => {
                            let keys: Vec<String> = keys.iter().map(|k| quote(k)).collect();
                            format!("cognate_goSession.Forget({})", keys.join(", "))
                        }
                        SessionOp::Regenerate { destroy } => {
                            format!("cognate_goSession.Regenerate({destroy})")
                        }
                        SessionOp::Migrate { destroy } => {
                            format!("cognate_goSession.Migrate({destroy})")
                        }
                    };
                    self.line(&line);
                }
            }
            // stancl/tenancy's `tenancy()->end()`: nothing to do outside a tenant, 501 inside one.
            S::EndTenant(location) => {
                self.uses("app/bridgeapp");
                self.line(&format!(
                    "if err := bridgeapp.EndTenant(r, {}); err != nil {{",
                    quote(location)
                ));
                self.depth += 1;
                self.fail_line("err");
                self.depth -= 1;
                self.line("}");
            }
            other => return unsupported("this statement", describe_s(other)),
        }
        Ok(())
    }

    fn if_chain(&mut self, branches: &[(E, Vec<S>)], otherwise: Option<&[S]>, at: usize) -> R<()> {
        let (cond, body) = &branches[at];
        let c = self.condition(cond)?;
        self.line(&format!("if {c} {{"));
        self.block(body)?;
        let rest = &branches[at + 1..];
        if !rest.is_empty() {
            // A later condition's lifted steps run only when the earlier ones were false.
            let mut probe = Gen::new(self.cx);
            probe.scopes = self.scopes.clone();
            probe.aliases = self.aliases.clone();
            let plain = probe.condition(&rest[0].0).is_ok() && probe.out.is_empty();
            if plain {
                let c = self.condition(&rest[0].0)?;
                self.line(&format!("}} else if {c} {{"));
                self.block(&rest[0].1)?;
                if rest.len() > 1 {
                    self.line("} else {");
                    self.depth += 1;
                    self.push_scope(BTreeMap::new());
                    let result = self.if_chain(branches, otherwise, at + 2);
                    self.pop_scope();
                    self.depth -= 1;
                    result?;
                    self.line("}");
                    return Ok(());
                }
            } else {
                self.line("} else {");
                self.depth += 1;
                self.push_scope(BTreeMap::new());
                let result = self.if_chain(branches, otherwise, at + 1);
                self.pop_scope();
                self.depth -= 1;
                result?;
                self.line("}");
                return Ok(());
            }
        }
        if let Some(o) = otherwise {
            self.line("} else {");
            self.block(o)?;
        }
        self.line("}");
        Ok(())
    }

    /// A condition as a Go boolean: PHP's truthiness for anything that isn't one.
    fn condition(&mut self, e: &E) -> R<String> {
        let (code, ty) = self.expr(e)?;
        Ok(match ty {
            Ty::Bool => bare(code),
            Ty::OptModel(_) => format!("{code} != nil"),
            t if truthy_is_not_nil(&t) => format!("{code} != nil"),
            _ => {
                self.uses("app/php");
                format!("php.Truthy({code})")
            }
        })
    }

    /// An expression as text (PHP's string conversion).
    fn text(&mut self, e: &E) -> R<String> {
        let (code, ty) = self.expr(e)?;
        Ok(match ty {
            Ty::Str => code,
            _ => {
                self.uses("app/php");
                format!("php.Str({code})")
            }
        })
    }

    fn expr(&mut self, e: &E) -> R<(String, Ty)> {
        Ok(match e {
            E::Str(s) => (quote(s), Ty::Str),
            E::Int(i) => (format!("int64({i})"), Ty::Int),
            E::Float(f) => {
                if !f.is_finite() {
                    return unsupported("a float that isn't finite", f.to_string());
                }
                if *f == 0.0 && f.is_sign_negative() {
                    // Go's constants have no negative zero.
                    self.uses("math");
                    return Ok(("math.Copysign(0, -1)".to_owned(), Ty::Float));
                }
                (format!("float64({f:?})"), Ty::Float)
            }
            E::Bool(b) => (b.to_string(), Ty::Bool),
            E::Null => ("nil".to_owned(), Ty::Null),
            E::Var(v, ty) => (
                self.go_name(v),
                self.lookup(v).cloned().unwrap_or_else(|| ty.clone()),
            ),
            E::JsonObject(items) => {
                self.uses("app/php");
                let mut parts = Vec::new();
                for (k, v) in items {
                    let code = self.json_value(v)?;
                    parts.push(format!("{{Key: {}, Value: {code}}}", quote(k)));
                }
                (format!("php.Object{{{}}}", parts.join(", ")), Ty::Json)
            }
            E::JsonArray(items) => {
                let mut parts = Vec::new();
                for v in items {
                    parts.push(self.json_value(v)?);
                }
                (format!("[]any{{{}}}", parts.join(", ")), Ty::Json)
            }
            E::ToJson(v) => (self.json_value(v)?, Ty::Json),
            E::Format(parts) => {
                let mut out = Vec::new();
                for p in parts {
                    match p {
                        E::Str(s) => out.push(quote(s)),
                        other => out.push(self.text(other)?),
                    }
                }
                match out.len() {
                    0 => ("\"\"".to_owned(), Ty::Str),
                    1 => (out.remove(0), Ty::Str),
                    _ => (self.hold(out.join(" + ")), Ty::Str),
                }
            }
            E::Binary(op, l, r, ty) => self.binary(*op, l, r, ty)?,
            E::Not(x) => {
                let c = self.condition(x)?;
                (format!("!({c})"), Ty::Bool)
            }
            E::Field(o, f, ty) => {
                let (base, oty) = self.expr(o)?;
                let model = match &oty {
                    Ty::Model(m) | Ty::OptModel(m) => self.model(m)?,
                    other => {
                        return unsupported("a field of this kind of value", format!("{other:?}"));
                    }
                };
                self.check_tiny(model, f, &base);
                let field = model_field(model, f);
                let code = format!("{base}.{field}");
                match model.fields.iter().find(|x| &x.name == f) {
                    // A JSON column is its decoded value (nil for null: PHP's `??` and
                    // `=== null` don't tell the two apart).
                    Some(x) if x.ty == FieldType::Json => {
                        if !plain_json(x) {
                            return unsupported(JSON_CAST_READ, json_cast_evidence(model, x));
                        }
                        self.uses("app/php");
                        if x.nullable {
                            (format!("php.JSONColumnPtr({code})"), Ty::Json)
                        } else {
                            (format!("php.JSONColumn({code})"), Ty::Json)
                        }
                    }
                    None => return unsupported("a model field the IR doesn't list", f.clone()),
                    _ => (code, ty.clone()),
                }
            }
            // The value PHP's array holds, or a 501 where the read's Go type isn't its own
            // (validate.go's Input...).
            E::InputField(o, key, ty, read, or_null) => {
                let (base, _) = self.expr(o)?;
                self.uses("app/php");
                let args = format!("({base}, {}, {or_null})", quote(key));
                if *read == InputRead::Raw || *ty == Ty::Json {
                    return Ok((format!("php.InputRaw{args}"), Ty::Json));
                }
                let (scalar, pointer) = match ty {
                    Ty::Opt(inner) => (&**inner, "Ptr"),
                    other => (other, ""),
                };
                let go = match scalar {
                    Ty::Str => "string",
                    Ty::Int => "int64",
                    Ty::Float => "float64",
                    Ty::Bool => "bool",
                    other => {
                        return unsupported("a validated value of this kind", format!("{other:?}"));
                    }
                };
                let reader = if *read == InputRead::Column {
                    "InputColumn"
                } else {
                    "InputExact"
                };
                (format!("php.{reader}{pointer}[{go}]{args}"), ty.clone())
            }
            E::Find { model, key } => {
                self.model(model)?;
                let (k, ty) = self.expr(key)?;
                let k = self.float_param(k, &ty);
                self.uses("app/php");
                self.uses("app/models");
                let t = self.fallible(format!("php.Find[models.{model}](r, {})", bare(k)));
                (t, Ty::OptModel(model.clone()))
            }
            E::FindOrFail { model, key, .. } => {
                let class = self.model(model)?.class.clone();
                let (k, ty) = self.expr(key)?;
                let k = self.float_param(k, &ty);
                self.uses("app/php");
                self.uses("app/models");
                let t = self.fallible(format!(
                    "php.Bind[models.{model}](r, {}, {})",
                    bare(k),
                    quote(&class)
                ));
                (t, Ty::Model(model.clone()))
            }
            E::Bind {
                model,
                class,
                key,
                column: None,
                bits: None,
                mysql_text: false,
                soft: false,
            } => {
                self.model(model)?;
                let (k, ty) = self.expr(key)?;
                let k = self.float_param(k, &ty);
                self.uses("app/php");
                self.uses("app/models");
                let t = self.fallible(format!(
                    "php.Bind[models.{model}](r, {}, {})",
                    bare(k),
                    quote(class)
                ));
                (t, Ty::Model(model.clone()))
            }
            // PHP's binding on another column: `where(column, text)->first()`, or its 404.
            E::Bind {
                model,
                class,
                key,
                column,
                bits,
                mysql_text,
                soft,
            } => {
                self.model(model)?;
                let column = column.as_deref().unwrap_or("id");
                let kept = if *soft {
                    r#".WhereNull("deleted_at")"#
                } else {
                    ""
                };
                let (k, ty) = self.expr(key)?;
                let k = self.float_param(bare(k), &ty);
                self.uses("app/php");
                self.uses("app/models");
                self.uses("go.laravel.com/model");
                if let Some(bits) = bits
                    && !mysql_text
                {
                    // The database reads the route's text (8: SQLite's one-byte integer).
                    let id = self.fallible(if *bits == 8 {
                        format!("php.TextIntKey({k})")
                    } else {
                        format!("php.IntKey(r, {k}, {bits}, \"eq\")")
                    });
                    let t = self.fallible(format!(
                        "php.QueryFirstOrMissing(r, model.Query[models.{model}]().Where(\"id\", \"=\", {id}){kept}, {k}, {})",
                        quote(class)
                    ));
                    return Ok((t, Ty::Model(model.clone())));
                }
                let found = self.fallible(format!(
                    "php.First(r, model.Query[models.{model}]().Where({}, \"=\", {k}){kept})",
                    quote(column)
                ));
                self.line(&format!("if {found} == nil {{"));
                self.depth += 1;
                self.fail_line(&format!("php.ModelNotFound({}, {k})", quote(class)));
                self.depth -= 1;
                self.line("}");
                let t = self.temp();
                self.line(&format!("{t} := *{found}"));
                (t, Ty::Model(model.clone()))
            }
            E::All { model } => {
                self.model(model)?;
                self.uses("go.laravel.com/model");
                self.uses("app/models");
                self.uses("app/php");
                let t = self.fallible(format!("php.Get(r, model.Query[models.{model}]())"));
                (t, Ty::Models(model.clone()))
            }
            E::Query {
                model,
                filters,
                order,
                limit,
                terminal,
                ..
            } => self.query(model, filters, order, *limit, terminal)?,
            E::Load {
                model,
                value,
                relations,
                paths,
                soft,
            } => {
                let m = self.model(model)?;
                let (v, vty) = self.expr(value)?;
                if !matches!(vty, Ty::Model(_)) {
                    return unsupported("load() on a value that may be null", format!("{vty:?}"));
                }
                let names: Vec<String> = relations.iter().map(|r| quote(r)).collect();
                let mut steps = Vec::new();
                for (path, rel) in paths.iter().zip(relations) {
                    let mut marks = Vec::new();
                    for (of, field) in path {
                        let found = self.model(of)?.relations.iter().find(|x| &x.field == field);
                        let Some(x) = found.filter(|x| super::models::loadable(x)) else {
                            return unsupported(
                                "loading a relation of this kind",
                                format!("{}::{rel}", m.class),
                            );
                        };
                        self.tiny_json(&Ty::Model(x.target.clone()));
                        marks.push((field.clone(), pascal(field)));
                    }
                    steps.push(marks);
                }
                let nested = steps.iter().any(|p| p.len() > 1);
                if nested && soft.as_deref().is_some_and(|s| !s.is_empty()) {
                    // Loading a relation again with its condition drops what was loaded below it.
                    return unsupported(
                        "a nested load() through a model with soft deletes",
                        format!("{}::{}", m.class, relations.join(", ")),
                    );
                }
                self.uses("app/php");
                let load = if nested { "LoadPaths" } else { "Load" };
                let t = self.fallible(format!("php.{load}(r, {}, {})", bare(v), names.join(", ")));
                if nested {
                    for l in mark_lines(&t, "val", &names.join(", "), &steps) {
                        self.line(&l);
                    }
                }
                // Load has no condition: these relations are loaded again with theirs.
                for (path, target) in soft.as_deref().unwrap_or_default() {
                    self.model(target)?;
                    self.uses("go.laravel.com/model");
                    self.uses("app/models");
                    let kept = self.query_closure(target, ".WhereNull(\"deleted_at\")");
                    self.line(&format!(
                        "if err := model.LoadWhere(r, &{t}, {}, {kept}); err != nil {{",
                        quote(path)
                    ));
                    self.depth += 1;
                    self.fail_line("err");
                    self.depth -= 1;
                    self.line("}");
                }
                (t, Ty::Model(model.clone()))
            }
            E::Uuid => {
                self.uses("app/php");
                ("php.UUID()".to_owned(), Ty::Str)
            }
            E::Random(n) => {
                let (code, ty) = self.expr(n)?;
                if ty != Ty::Int {
                    return unsupported("Str::random() of a length that isn't an integer", "");
                }
                self.uses("app/php");
                (format!("php.Random({})", bare(code)), Ty::Str)
            }
            E::ToText(v) => (self.text(v)?, Ty::Str),
            E::IfElse(c, a, b) => self.if_else(c, a, b)?,
            E::UnwrapOr(v, d) => self.unwrap_or(v, d)?,
            E::Func(name, args) => self.func(name, args)?,
            E::Some(x) => {
                let (code, ty) = self.expr(x)?;
                if is_handle(&ty) {
                    // An object of the services is nullable as it is.
                    return Ok((code, Ty::Opt(Box::new(ty))));
                }
                self.uses("app/php");
                (format!("php.Ptr({})", bare(code)), Ty::Opt(Box::new(ty)))
            }
            E::Header(name) => {
                self.uses("app/php");
                (
                    format!("php.Header(r, {})", quote(name)),
                    Ty::Opt(Box::new(Ty::Str)),
                )
            }
            E::BearerToken => {
                self.uses("app/php");
                ("php.BearerToken(r)".to_owned(), Ty::Opt(Box::new(Ty::Str)))
            }
            E::Elvis(a, b, ty) => {
                let (ac, _) = self.expr(a)?;
                let (bc, _, steps) = self.right_side(b)?;
                self.uses("app/php");
                if let Some(steps) = steps {
                    let held = self.temp();
                    self.line(&format!("{held} := {}", bare(ac)));
                    let t = self.temp();
                    let (go, left) = match ty {
                        Ty::Str => ("string", format!("*{held}")),
                        _ => ("*string", held.clone()),
                    };
                    self.line(&format!("var {t} {go}"));
                    self.line(&format!("if {held} != nil && php.Truthy(*{held}) {{"));
                    self.line(&format!("\t{t} = {left}"));
                    self.line("} else {");
                    self.out.push_str(&steps);
                    self.line(&format!("\t{t} = {}", bare(bc)));
                    self.line("}");
                    return Ok((t, ty.clone()));
                }
                match ty {
                    Ty::Str => (format!("php.ElvisStr({}, {})", bare(ac), bare(bc)), Ty::Str),
                    _ => (
                        format!("php.ElvisOpt({}, {})", bare(ac), bare(bc)),
                        Ty::Opt(Box::new(Ty::Str)),
                    ),
                }
            }
            E::IsNull(v, is_null) => {
                let (code, _) = self.expr(v)?;
                let op = if *is_null { "==" } else { "!=" };
                (format!("({code} {op} nil)"), Ty::Bool)
            }
            E::FieldIsNull {
                object,
                field,
                is_null,
            } => {
                let (base, oty) = self.expr(object)?;
                let model = match &oty {
                    Ty::Model(m) | Ty::OptModel(m) => self.model(m)?,
                    other => {
                        return unsupported("a field of this kind of value", format!("{other:?}"));
                    }
                };
                self.check_tiny(model, field, &base);
                let op = if *is_null { "==" } else { "!=" };
                (
                    format!("({base}.{} {op} nil)", model_field(model, field)),
                    Ty::Bool,
                )
            }
            E::Sha256(x) => {
                let t = self.text(x)?;
                self.uses("app/php");
                (format!("php.SHA256({})", bare(t)), Ty::Str)
            }
            E::Now => {
                self.uses("app/php");
                ("php.Now(r)".to_owned(), Ty::Time)
            }
            E::Input(key) => {
                self.uses("app/php");
                self.reads_input = true;
                (
                    format!("php.InputText(r, {})", quote(key)),
                    Ty::Opt(Box::new(Ty::Str)),
                )
            }
            // `Model::find($value)` with an array value or text: its key, no query for null.
            E::FindJson { model, key, int } => {
                self.model(model)?;
                let (code, _) = self.expr(key)?;
                self.uses("app/php");
                self.uses("app/models");
                let t = self.fallible(format!(
                    "php.FindJSON[models.{model}](r, {}, {})",
                    bare(code),
                    int.unwrap_or(0)
                ));
                (t, Ty::OptModel(model.clone()))
            }
            E::JsonGet { value, key, strict } => {
                let (code, ty) = self.expr(value)?;
                if ty != Ty::Json {
                    return unsupported(
                        "`$a['key']` on a value that isn't an array",
                        format!("{ty:?}"),
                    );
                }
                self.uses("app/php");
                let t = self.fallible(format!(
                    "php.JSONGet({}, {}, {strict})",
                    bare(code),
                    quote(key)
                ));
                (t, Ty::Json)
            }
            E::JsonTruthy(v) => {
                let (code, _) = self.expr(v)?;
                self.uses("app/php");
                (format!("php.Truthy({})", bare(code)), Ty::Bool)
            }
            E::JsonResponse { .. }
            | E::Text { .. }
            | E::Redirect { .. }
            | E::NoContent
            | E::View { .. } => (self.response(e)?, Ty::Response),
            E::Service {
                class,
                ctor,
                method,
                args,
                returns,
            } => self.service(&class.name, ctor, &method.name, args, returns)?,
            E::OnConnection(name, inner) => self.central(inner, name.strip_prefix("config:"))?,
            E::Island { binds, value, back } => self.island_value(binds, value, *back)?,
            E::App(a) => match &**a {
                AppE::Query(q) => self.app_query(q)?,
                AppE::Call {
                    function,
                    args,
                    locale,
                    tenant,
                    ..
                } => {
                    let _ = locale;
                    let Some(sig) = self.cx.functions.get(function).cloned() else {
                        return unsupported(OMITTED_CALL, function.clone());
                    };
                    // Cognate marks the call (`AppE::Call::tenant`) as it marks the function.
                    if *tenant != sig.tenant {
                        return unsupported(
                            "a call whose tenant mark differs from its function's",
                            function.clone(),
                        );
                    }
                    let mut a = vec!["r".to_owned()];
                    for x in args {
                        // A model the function writes (`AppE::RefMut`): its address, so the
                        // callee's writes are the caller's model's, as PHP passes the object.
                        if let E::App(b) = x
                            && let AppE::RefMut { var, model } = &**b
                        {
                            match self.lookup(var) {
                                Some(Ty::Model(m)) if m == model => {}
                                other => {
                                    return unsupported(
                                        "a model to write, passed as a value of another type",
                                        format!("{function}: {other:?}"),
                                    );
                                }
                            }
                            let go = self.go_name(var);
                            // A model the caller was itself passed to write is a pointer already.
                            match go.strip_prefix("(*").and_then(|v| v.strip_suffix(')')) {
                                Some(ptr) => a.push(ptr.to_owned()),
                                None => a.push(format!("&{go}")),
                            }
                            continue;
                        }
                        let (code, _) = self.expr(x)?;
                        a.push(bare(code));
                    }
                    let call = format!("{}({})", sig.go, a.join(", "));
                    if sig.tenant {
                        if let Some(why) = self.tenant_call_refused() {
                            return unsupported(TENANT_CALL, format!("{function}: {why}"));
                        }
                        // It may start a tenant, which PHP keeps for the rest of the request:
                        // the caller goes on with the request it returns.
                        self.tenant = true;
                        let rq = self.temp();
                        let value = if sig.ret == Ty::Null {
                            self.line(&format!("{rq}, err := {call}"));
                            None
                        } else {
                            let t = self.temp();
                            self.line(&format!("{rq}, {t}, err := {call}"));
                            Some(t)
                        };
                        self.line("if err != nil {");
                        self.depth += 1;
                        self.fail_line("err");
                        self.depth -= 1;
                        self.line("}");
                        self.line(&format!("r = {rq}"));
                        match value {
                            None => ("nil".to_owned(), Ty::Null),
                            Some(t) => (t, sig.ret.clone()),
                        }
                    } else if sig.ret == Ty::Null {
                        self.line(&format!("if err := {call}; err != nil {{"));
                        self.depth += 1;
                        self.fail_line("err");
                        self.depth -= 1;
                        self.line("}");
                        ("nil".to_owned(), Ty::Null)
                    } else {
                        (self.fallible(call), sig.ret.clone())
                    }
                }
                // Go already stores small integers as int64. A nullable field
                // stays *int64 until the branch that checked it unwraps it.
                AppE::Widen(x, _) => self.expr(x)?,
                AppE::Url(x) => {
                    let t = self.text(x)?;
                    self.uses("app/php");
                    (format!("php.URL(r, {})", bare(t)), Ty::Str)
                }
                AppE::PageState {
                    total,
                    per_page,
                    sides,
                    query,
                    previous,
                    next,
                } => {
                    self.uses("app/php");
                    self.reads_input = true;
                    // PHP evaluates the size before the count's query runs.
                    let (size, _) = self.expr(per_page)?;
                    let (total, _) = self.expr(total)?;
                    let previous = self.text(previous)?;
                    let next = self.text(next)?;
                    let t = self.fallible(format!(
                        "php.PageState(r, {}, {}, {sides}, {query}, {}, {})",
                        bare(total),
                        bare(size),
                        bare(previous),
                        bare(next)
                    ));
                    (t, Ty::Json)
                }
                AppE::RouteParam(name) => (format!("r.PathValue({})", quote(name)), Ty::Str),
                AppE::RouteKey(name) => {
                    self.uses("app/php");
                    let text = self.hold(format!("r.PathValue({})", quote(name)));
                    // As `php.Params` does for the handler.
                    self.line(&format!("if php.EncodedSlash(r) || {text} == \"\" {{"));
                    self.depth += 1;
                    self.fail_line("php.NotTranslatedHere(\"a request without the route parameter, or with an encoded slash (%2F) in its path\")");
                    self.depth -= 1;
                    self.line("}");
                    (text, Ty::Str)
                }
                AppE::Attribute { name, ty } => {
                    self.uses("app/php");
                    match ty {
                        Ty::Model(m) => {
                            self.model(m)?;
                            self.uses("app/models");
                            (
                                format!("php.AttributeModel[models.{m}](r, {})", quote(name)),
                                Ty::OptModel(m.clone()),
                            )
                        }
                        Ty::Json => (format!("php.Attribute(r, {})", quote(name)), Ty::Json),
                        other => {
                            return unsupported(
                                "`$request->attributes->get()` of this type",
                                format!("{other:?}"),
                            );
                        }
                    }
                }
                AppE::HasAttribute(name) => {
                    self.uses("app/php");
                    (format!("php.HasAttribute(r, {})", quote(name)), Ty::Bool)
                }
                AppE::QueryParam(key) => {
                    self.uses("app/php");
                    (
                        format!("php.QueryText(r, {})", quote(key)),
                        Ty::Opt(Box::new(Ty::Str)),
                    )
                }
                // `$request->ip()`: ?string in Cognate's IR (PHP's ip() may give null), so a
                // pointer, as `context_ip`; Laravel Go always knows the peer's address.
                AppE::ClientIp => {
                    self.uses("app/php");
                    ("php.Ptr(r.IP())".to_owned(), Ty::Opt(Box::new(Ty::Str)))
                }
                // The Go models remember the order their relations were loaded in.
                AppE::Php {
                    op: "load_order",
                    args,
                } => self.expr(&args[0])?,
                AppE::Php { op, args } => self.php_op(op, args)?,
                // An exception as a value (Cognate's body_try.rs): `$e->getMessage()` of a caught
                // one (php.ExceptionMessage: PHP's message, or fails closed for a Go error PHP
                // would have raised with the driver's text) and `$e instanceof X` (its class
                // chain); `new X(..)` with values of the request, thrown or passed on, and an app
                // class's getters, which read the properties it was built with.
                AppE::Exc(x) => {
                    use cognate_gen::body::try_::ExcE;
                    match &**x {
                        ExcE::Message(of) => {
                            let (code, ty) = self.expr(of)?;
                            if !matches!(ty, Ty::Exc(_)) {
                                return unsupported(
                                    "getMessage() of a value that isn't an exception",
                                    format!("{ty:?}"),
                                );
                            }
                            self.uses("app/php");
                            let t = self.fallible(format!("php.ExceptionMessage({})", bare(code)));
                            (t, Ty::Str)
                        }
                        ExcE::Is { of, class } => {
                            let (code, ty) = self.expr(of)?;
                            if !matches!(ty, Ty::Exc(_)) {
                                return unsupported(
                                    "instanceof of a value that isn't an exception",
                                    format!("{ty:?}"),
                                );
                            }
                            (
                                format!("{}.InstanceOf({})", bare(code), quote(class)),
                                Ty::Bool,
                            )
                        }
                        ExcE::New {
                            classes,
                            message,
                            props,
                            ..
                        } => self.new_exception(classes, message, props)?,
                        // The Go error is PHP's exception itself: `throw` returns it.
                        ExcE::Raise(of) => {
                            let (code, ty) = self.expr(of)?;
                            if !matches!(ty, Ty::Exc(_)) {
                                return unsupported(
                                    "`throw` of a value that isn't an exception",
                                    format!("{ty:?}"),
                                );
                            }
                            (code, ty)
                        }
                        ExcE::Prop { of, name, int } => {
                            let (code, ty) = self.expr(of)?;
                            if !matches!(ty, Ty::Exc(_)) {
                                return unsupported(
                                    "a property of a value that isn't an exception",
                                    format!("{ty:?}"),
                                );
                            }
                            let (read, ty) = if *int {
                                ("PropInt", Ty::Int)
                            } else {
                                ("PropStr", Ty::Str)
                            };
                            (format!("{}.{read}({})", bare(code), quote(name)), ty)
                        }
                    }
                }
                // `new X(..)` of one of the app's exceptions, with literal arguments.
                AppE::Exception(new) => {
                    use cognate_gen::exceptions::ExcLit;
                    let lit = |v: &ExcLit| match v {
                        ExcLit::Str(s) => quote(s),
                        ExcLit::Int(n) => quote(&n.to_string()),
                    };
                    let classes: Vec<String> = new.classes.iter().map(|c| quote(c)).collect();
                    let message = new
                        .message
                        .as_ref()
                        .map(lit)
                        .unwrap_or_else(|| "\"\"".to_owned());
                    let props: Vec<String> = new
                        .props
                        .iter()
                        .map(|(p, v)| {
                            let value = match v {
                                ExcLit::Str(s) => quote(s),
                                ExcLit::Int(n) => format!("int64({n})"),
                            };
                            format!("{{Key: {}, Value: {value}}}", quote(p))
                        })
                        .collect();
                    self.uses("app/php");
                    let props = if props.is_empty() {
                        String::new()
                    } else {
                        format!(", Props: php.Object{{{}}}", props.join(", "))
                    };
                    (
                        format!(
                            "&php.Exception{{Classes: []string{{{}}}, Message: {message}{props}}}",
                            classes.join(", ")
                        ),
                        Ty::Exc(new.classes.first().cloned().unwrap_or_default()),
                    )
                }
                AppE::Rethrow(v) => {
                    let ty = self.lookup(v).cloned().unwrap_or(Ty::Exc(String::new()));
                    (self.go_name(v), ty)
                }
                // An object the container gives: a provider-filled singleton or a new object (its
                // constructor may throw).
                AppE::Booted { class, booted } => {
                    let go = super::services::go_ty_in(
                        &cognate_gen::php_ir::Ty::Obj(class.clone()),
                        "services.",
                    )
                    .map_err(|why| Unsupported {
                        construct: "an object of this kind".to_owned(),
                        evidence: why,
                        services: false,
                        also: Vec::new(),
                    })?;
                    let make = if *booted {
                        format!("services.{}_CognateBooted(rt)", class.name)
                    } else {
                        format!("services.New{}(rt)", class.name)
                    };
                    self.uses("app/services");
                    self.uses("app/phprt");
                    let outer = "\t".repeat(self.depth);
                    let inner = "\t".repeat(self.depth + 1);
                    let t = self.fallible(format!(
                        "phprt.CatchIn(r, func(rt *phprt.Rt) {go} {{\n{inner}return {make}\n{outer}}})"
                    ));
                    (
                        t,
                        Ty::Obj(
                            class.fqn.clone(),
                            cognate_gen::body::ObjTy::Service(class.clone()),
                        ),
                    )
                }
                AppE::PreferredLanguage(list) => {
                    let (code, ty) = self.expr(list)?;
                    if ty != Ty::Json {
                        return unsupported(
                            "getPreferredLanguage() of something other than a list",
                            format!("{ty:?}"),
                        );
                    }
                    self.uses("app/php");
                    (format!("php.PreferredLanguage(r, {})", bare(code)), Ty::Str)
                }
                AppE::OptField { of, field, .. } => self.opt_field(of, field)?,
                AppE::OptChain { of, body } => self.opt_chain(of, body, false)?,
                AppE::OptThen { of, body } => self.opt_chain(of, body, true)?,
                AppE::Column { value, col } => self.column(value, col)?,
                // `$x->field` on a model that may be null, without `?->`: PHP's warning
                // (Laravel's ErrorException) when it is.
                AppE::MustField {
                    of,
                    field,
                    nullable,
                    ..
                } => {
                    let (code, ty) = self.expr(of)?;
                    let Ty::OptModel(m) = &ty else {
                        return unsupported(
                            "a field read on a value that isn't a model",
                            format!("{ty:?}"),
                        );
                    };
                    let model = self.model(m)?;
                    let Some(f) = model.fields.iter().find(|x| &x.name == field) else {
                        return unsupported("a model field the IR doesn't list", field.clone());
                    };
                    // A JSON column is its decoded value, as `?->` reads it (`opt_field`).
                    if f.ty == FieldType::Json {
                        if !plain_json(f) {
                            return unsupported(JSON_CAST_READ, json_cast_evidence(model, f));
                        }
                        let go_field = model_field(model, field);
                        self.uses("app/php");
                        let t =
                            self.fallible(format!("php.Must({}, {})", bare(code), quote(field)));
                        let read = if f.nullable {
                            "php.JSONColumnPtr"
                        } else {
                            "php.JSONColumn"
                        };
                        return Ok((format!("{read}({t}.{go_field})"), Ty::Json));
                    }
                    let Some(base) = column_ty(&f.ty) else {
                        return unsupported(
                            "a field read of a column of this type",
                            format!("{:?}", f.ty),
                        );
                    };
                    let go_field = model_field(model, field);
                    self.uses("app/php");
                    let t = self.fallible(format!("php.Must({}, {})", bare(code), quote(field)));
                    self.check_tiny(model, field, &t);
                    let ty = if *nullable || f.nullable {
                        Ty::Opt(Box::new(base))
                    } else {
                        base
                    };
                    (format!("{t}.{go_field}"), ty)
                }
                AppE::ModelColl(op) => self.coll(op)?,
                AppE::RecordNew { ty, fields } => self.new_record(ty, fields)?,
                AppE::RecordField { base, field } => {
                    let (code, ty) = self.expr(base)?;
                    let Ty::Record(fqn) = &ty else {
                        return unsupported(
                            "a property of a value that isn't a value object",
                            format!("{ty:?}"),
                        );
                    };
                    let def = record(self.cx.app, fqn)?;
                    let Some(f) = def.fields.iter().find(|f| f.rust == *field) else {
                        return unsupported("a property the IR doesn't list", field.clone());
                    };
                    (format!("{code}.{}", pascal(&f.rust)), f.ty.clone())
                }
                AppE::ClassDispatch { class, iface, arms } => {
                    self.class_dispatch(class, iface, arms)?
                }
                AppE::Coll(c) => self.coll_size(c)?,
                AppE::Related {
                    of,
                    of_optional,
                    target,
                    kind,
                    fk,
                    fk_nullable,
                    other,
                    soft: _,
                } => self.related(of, *of_optional, target, kind, fk, *fk_nullable, other)?,
                AppE::MatchSome {
                    var,
                    some,
                    none,
                    truthy_text,
                } => {
                    let ptr = self.go_name(var);
                    let inner = match self.lookup(var) {
                        Some(Ty::Opt(x)) => (**x).clone(),
                        Some(Ty::OptModel(m)) => Ty::Model(m.clone()),
                        other => {
                            return unsupported(
                                "a match on a value that isn't optional",
                                format!("{other:?}"),
                            );
                        }
                    };
                    let cond = if *truthy_text {
                        self.uses("app/php");
                        format!("{ptr} != nil && php.Truthy(*{ptr})")
                    } else {
                        format!("{ptr} != nil")
                    };
                    self.if_else_with(cond, Some((var.clone(), inner, ptr)), some, none)?
                }
                // `$request->validate([...])`: the values, or the array PHP returns.
                AppE::Validated { path, ignored } | AppE::ValidatedJson { path, ignored, .. } => {
                    let name = path.rsplit("::").next().unwrap_or(path);
                    if !self.cx.inputs.contains(name) {
                        return unsupported(
                            "a validated input the target didn't render",
                            name.to_owned(),
                        );
                    }
                    self.uses("app/inputs");
                    let mut args = String::from("r");
                    for e in ignored {
                        args = format!("{args}, {}", self.text(e)?);
                    }
                    let t = self.fallible(format!("inputs.Validate{name}({args})"));
                    match &**a {
                        AppE::ValidatedJson { .. } => (format!("{t}.Array()"), Ty::Json),
                        _ => (t, Ty::Input(name.to_owned())),
                    }
                }
                AppE::Upload(u) => {
                    self.uploads = true;
                    let of = self.expr(&u.of)?.0;
                    match &u.store {
                        None => (format!("{of}.HasFile({})", quote(&u.key)), Ty::Bool),
                        Some((directory, disk)) => {
                            self.uses("app/php");
                            let directory = self.expr(directory)?.0;
                            let modes = match disk.public {
                                Some(true) => "Directory: 0o755, File: 0o644",
                                Some(false) => "Directory: 0o700, File: 0o600",
                                None => "Directory: 0o700",
                            };
                            let call = format!(
                                "{of}.StoreFile(r, {}, {directory}, php.Disk{{Root: {}, {modes}}})",
                                quote(&u.key),
                                quote(&disk.root)
                            );
                            (self.fallible(call), Ty::Str)
                        }
                    }
                }
                AppE::ValidatedPick { of, keys } => {
                    let keys: Vec<String> = keys.iter().map(|k| quote(k)).collect();
                    let of = self.expr(of)?.0;
                    (format!("{of}.Only({})", keys.join(", ")), Ty::Json)
                }
                AppE::Upsert(u) => {
                    let (m, _) = self.upsert(u)?;
                    (m, Ty::Model(u.model.clone()))
                }
                AppE::Login(l) => self.login(l)?,
                AppE::Create {
                    model,
                    fields,
                    sent,
                    ..
                } => self.create(model, fields, sent)?,
                AppE::NoneOf(ty) => {
                    let t = self.typ(ty)?;
                    (format!("({t})(nil)"), ty.clone())
                }
                AppE::Held {
                    of,
                    columns,
                    left,
                    when,
                    sent,
                    moved,
                } => {
                    let (mut code, ty) = self.held(of, columns, left, when.as_deref())?;
                    for (c, before, e) in moved {
                        let before: Vec<String> = before.iter().map(|b| quote(b)).collect();
                        let there = bare(self.expr(e)?.0);
                        code = format!(
                            "php.HeldMoved({code}, {}, []string{{{}}}, {there})",
                            quote(c),
                            before.join(", ")
                        );
                    }
                    let mut out = Vec::new();
                    for (c, e) in sent {
                        out.push(format!("{}: {}", quote(c), bare(self.expr(e)?.0)));
                    }
                    if out.is_empty() {
                        (code, ty)
                    } else {
                        (
                            format!(
                                "php.HeldSent({code}, map[string]bool{{{}}})",
                                out.join(", ")
                            ),
                            ty,
                        )
                    }
                }
                // Auth::guard('x')->check() / guest() / id() on a guard only the PHP app logs
                // users in to: PHP finds the user from the browser's cookies (bridge auth/user).
                AppE::PhpGuard { guard, ask } => {
                    self.uses("app/bridgeapp");
                    let t = self.fallible(format!("bridgeapp.PhpUserOn(r, {})", quote(guard)));
                    match *ask {
                        "guest" => (format!("({t} == nil)"), Ty::Bool),
                        "id" => (format!("bridgeapp.UserID({t})"), Ty::Json),
                        _ => (format!("({t} != nil)"), Ty::Bool),
                    }
                }
                AppE::GuardUser { guard, class, .. } => {
                    self.uses("app/bridgeapp");
                    let t = self.fallible(format!(
                        "bridgeapp.GuardUserOn(r, {}, {})",
                        quote(guard),
                        quote(class)
                    ));
                    (t, Ty::Opt(Box::new(Ty::PhpUser)))
                }
                AppE::GuardUserGet { of, what, name } => {
                    let (code, ty) = self.expr(of)?;
                    if ty != Ty::PhpUser {
                        return unsupported(
                            "a guard user's key, class or attribute on a value that may be null",
                            format!("{ty:?}"),
                        );
                    }
                    match *what {
                        "key" => (format!("{code}.Key()"), Ty::Json),
                        "class" => (format!("{code}.Class"), Ty::Str),
                        _ => (format!("{code}.Attribute({})", quote(name)), Ty::Json),
                    }
                }
                AppE::Clock { op, args } => self.clock(op, args)?,
                // `$request->input('key')` where the request may not have the key (the value of
                // `$request->integer()`): nil then.
                AppE::InputValue(key) => {
                    self.uses("app/php");
                    self.reads_input = true;
                    (
                        format!("php.InputOpt(r, {})", quote(key)),
                        Ty::Opt(Box::new(Ty::Json)),
                    )
                }
                AppE::Loaded {
                    of,
                    of_optional,
                    field,
                    many,
                    ..
                } => self.loaded(of, *of_optional, field, *many)?,
                AppE::ViewLoad {
                    value,
                    many,
                    paths,
                    clauses,
                } => self.view_load(value, *many, paths, clauses)?,
                AppE::Fresh { model, of } => self.fresh(model, of)?,
                AppE::RawAttributes { var, attrs, when } => {
                    self.raw_attributes(var, attrs, when)?
                }
                AppE::MapModels { list, var, body } => self.map_models(list, var, body)?,
                other => {
                    return unsupported(
                        "an app-level expression (body_app)",
                        format!("AppE::{}", describe_dbg(other)),
                    );
                }
            },
            E::Worker(w) => self.worker(w)?,
            E::SelfField(ThisProp::Field(f), ty) => self.job_property(f, ty)?,
            E::Console(c) => {
                let cognate_gen::body::console::ConsoleE::EnumValue {
                    model,
                    field,
                    nullable,
                } = &**c
                else {
                    return unsupported("a console expression (body_console)", describe_e(e));
                };
                let (base, oty) = self.expr(model)?;
                let Ty::Model(m) = &oty else {
                    return unsupported("a field of this kind of value", format!("{oty:?}"));
                };
                let model = self.model(m)?;
                let listed =
                    model
                        .fields
                        .iter()
                        .find(|f| &f.name == field)
                        .and_then(|f| match &f.ty {
                            FieldType::Enum(n) => self.cx.app.enums.iter().find(|e| &e.name == n),
                            _ => None,
                        });
                let Some(listed) = listed else {
                    return unsupported("an enum the IR doesn't list", field.clone());
                };
                let mut args = vec![
                    format!("{base}.{}", model_field(model, field)),
                    quote(&listed.php_class),
                ];
                args.extend(listed.variants.iter().map(|(_, v)| quote(v)));
                let args = args.join(", ");
                self.uses("app/php");
                if *nullable {
                    (
                        format!("php.CaseValueOrNull({args})"),
                        Ty::Opt(Box::new(Ty::Str)),
                    )
                } else {
                    (format!("php.CaseValue({args})"), Ty::Str)
                }
            }
            E::Http(h) => self.http(h)?,
            E::Trans {
                key,
                replace,
                locale,
                json,
            } => {
                let k = self.text(key)?;
                let rep = self.replace_object(replace)?;
                let loc = match locale {
                    Some(l) => bare(self.text(l)?),
                    None => "\"\"".to_owned(),
                };
                self.uses("app/php");
                if *json {
                    (format!("php.Trans(r, {}, {rep}, {loc})", bare(k)), Ty::Json)
                } else {
                    (
                        format!("php.TransText(r, {}, {rep}, {loc})", bare(k)),
                        Ty::Str,
                    )
                }
            }
            E::TransChoice {
                key,
                number,
                countable,
                refuses: _,
                replace,
                locale,
            } => {
                let k = self.text(key)?;
                let (n, nt) = self.expr(number)?;
                let n = match (countable, &nt) {
                    (true, Ty::Models(_) | Ty::Json) if nt != Ty::Json => {
                        format!("float64(len({}))", bare(n))
                    }
                    (false, Ty::Int) => format!("float64({})", bare(n)),
                    (false, Ty::Float) => bare(n),
                    _ => {
                        return unsupported(
                            "trans_choice() of this kind of number",
                            format!("{nt:?}"),
                        );
                    }
                };
                let rep = self.replace_object(replace)?;
                let loc = match locale {
                    Some(l) => bare(self.text(l)?),
                    None => "\"\"".to_owned(),
                };
                self.uses("app/php");
                (
                    format!("php.TransChoice(r, {}, {n}, {rep}, {loc})", bare(k)),
                    Ty::Str,
                )
            }
            E::Locale => {
                self.uses("app/php");
                ("php.Locale(r)".to_owned(), Ty::Str)
            }
            E::DefaultLocale => {
                self.uses("app/php");
                ("php.DefaultLocale".to_owned(), Ty::Str)
            }
            other => return unsupported("this expression", describe_e(other)),
        })
    }

    /// `attach()`, `detach()`, `sync()` and `toggle()` of a many-to-many relation, as
    /// `php.JoinTable` runs them.
    fn join_table_call(&mut self, op: &str, args: &[E]) -> R<(String, Ty)> {
        let [table @ .., key, ids] = args else {
            return unsupported("a many-to-many relation's write", op);
        };
        let mut fields = Vec::new();
        for (name, value) in ["Table", "Own", "Related", "CreatedAt", "UpdatedAt"]
            .iter()
            .zip(table)
        {
            if let E::Str(s) = value
                && !s.is_empty()
            {
                fields.push(format!("{name}: {}", quote(s)));
            }
        }
        let key = bare(self.expr(key)?.0);
        let ids = bare(self.expr(ids)?.0);
        self.uses("app/php");
        let (call, keep, ty) = match op {
            "pivot_attach" => ("Attach", "", Ty::Null),
            "pivot_detach" => ("Detach", "", Ty::Int),
            "pivot_toggle" => ("Toggle", "", Ty::Json),
            "pivot_keep" => ("Sync", ", true", Ty::Json),
            _ => ("Sync", ", false", Ty::Json),
        };
        let t = self.fallible(format!(
            "php.JoinTable{{{}}}.{call}(r, {key}, {ids}{keep})",
            fields.join(", ")
        ));
        Ok((t, ty))
    }

    /// `AppE::Php`: one of the runtime operations of Cognate's `src/php.rs` (PHP's semantics on
    /// JSON values and conversions), with the type Cognate's translation gave it.
    fn php_op(&mut self, op: &str, args: &[E]) -> R<(String, Ty)> {
        if op.starts_with("pivot_") {
            return self.join_table_call(op, args);
        }
        // The Go models show their `pivot`s themselves (`models.rs`).
        if op == "with_pivots" {
            return self.expr(&args[0]);
        }
        // A model field the enclosing `if` checked against null: its value.
        if op == "checked" {
            return match self.expr(&args[0])? {
                (code, Ty::Opt(t))
                    if matches!(*t, Ty::Int | Ty::Str | Ty::Bool | Ty::Float | Ty::Time) =>
                {
                    Ok((format!("(*{code})"), *t))
                }
                (_, ty) => unsupported("a checked field of this type", format!("{ty:?}")),
            };
        }
        // A conversion before the first write, for its 501 alone.
        if op == "only_stops" {
            self.uses("app/php");
            if cognate_gen::body::casts_query(&args[0]) {
                self.line("if err := php.OnlyStops(func() (err error) {");
                self.depth += 1;
                self.line("defer php.Raised(&err)");
                let (value, _) = self.expr(&args[0])?;
                self.line(&format!("_ = {}", bare(value)));
                self.line("return nil");
                self.depth -= 1;
                self.line("}()); err != nil {");
                self.depth += 1;
                self.fail_line("err");
                self.depth -= 1;
                self.line("}");
                return Ok(("true".to_owned(), Ty::Bool));
            }
            self.only_stops = true;
            let answer = self.expr(&args[0]);
            self.only_stops = false;
            return answer;
        }
        if let ("ids_fit" | "password_fits" | "hashed_fits" | "opt_hashed_fits", [value]) =
            (op, args)
        {
            self.uses("app/php");
            let value = match op {
                "ids_fit" => bare(self.expr(value)?.0),
                "password_fits" => self.json_value(value)?,
                "hashed_fits" => format!("php.Ptr({})", bare(self.expr(value)?.0)),
                _ => bare(self.expr(value)?.0),
            };
            let call = match op {
                "ids_fit" => "IDsFit",
                "password_fits" => "PasswordFits",
                _ => "HashedFits",
            };
            let t = self.fallible(format!("php.{call}({value})"));
            return Ok((t, Ty::Bool));
        }
        // Whether the setting names a connection. Only a variable may leave it without a name.
        if let ("connection_named", [E::Str(key)]) = (op, args) {
            let Some(env) = self.setting_variable(key) else {
                return Ok(("true".to_owned(), Ty::Bool));
            };
            self.uses("app/php");
            let call = format!("php.ConnectionNamed({}, {})", quote(key), quote(env));
            return Ok((self.fallible(call), Ty::Bool));
        }
        // `(string) $request->query('key', 'default')`.
        if let ("query_cast", [E::App(read), E::Str(default)]) = (op, args)
            && let AppE::QueryParam(key) = &**read
        {
            self.uses("app/php");
            return Ok((
                format!("php.QueryCast(r, {}, {})", quote(key), quote(default)),
                Ty::Str,
            ));
        }
        if let ("enum_from_text" | "opt_enum_from_text", [text, E::Str(name)]) = (op, args) {
            let Some(listed) = self.cx.app.enums.iter().find(|e| &e.name == name) else {
                return unsupported("an enum the IR doesn't list", name.clone());
            };
            let cases: Vec<String> = listed.variants.iter().map(|(_, v)| quote(v)).collect();
            let cases = cases.join(", ");
            self.uses("app/php");
            let (text, ty) = self.expr(text)?;
            let to = if op == "enum_from_text" {
                "EnumFromText"
            } else {
                "OptEnumFromText"
            };
            let t = self.fallible(format!("php.{to}({}, {cases})", bare(text)));
            return Ok((t, ty));
        }
        if let ("hash_make" | "hash_check", [password, hash @ ..]) = (op, args) {
            self.uses("app/php");
            let password = self.json_value(password)?;
            return Ok(match hash.first() {
                None => {
                    let t = self.fallible(format!("php.HashMake(r, {password})"));
                    (t, Ty::Str)
                }
                Some(hash) => {
                    let (hash, _) = self.expr(hash)?;
                    let t = self.fallible(format!("php.HashCheck({password}, {})", bare(hash)));
                    (t, Ty::Bool)
                }
            });
        }
        let mut a = Vec::new();
        for (i, x) in args.iter().enumerate() {
            // `$a ?? $b`: `$b`'s own steps run only when `$a` is null.
            if i == 1 && args.len() == 2 && matches!(op, "json_or" | "or_else") {
                let (code, ty, steps) = self.right_side(x)?;
                if let Some(steps) = steps {
                    let (left, lt) = a.remove(0);
                    return self.when_missing(op, left, lt, code, ty, &steps);
                }
                a.push((code, ty));
                continue;
            }
            a.push(self.expr(x)?);
        }
        let types: Vec<&Ty> = a.iter().map(|(_, t)| t).collect();
        let code = |i: usize| bare(a[i].0.clone());
        Ok(match (op, types.as_slice()) {
            ("json_union", [Ty::Json, Ty::Json]) => {
                let t = self.array_operation(format!(
                    "phprt.Add(phprt.FromJSON({}), phprt.FromJSON({}))",
                    code(0),
                    code(1)
                ));
                (t, Ty::Json)
            }
            ("cloned", [Ty::Models(m)]) => {
                self.uses("slices");
                (format!("slices.Clone({})", code(0)), Ty::Models(m.clone()))
            }
            ("request_all", []) => {
                self.uses("app/php");
                self.reads_input = true;
                ("php.AllInput(r)".to_owned(), Ty::Json)
            }
            ("tenancy_initialized", []) => {
                self.uses("app/bridgeapp");
                ("bridgeapp.TenancyInitialized(r)".to_owned(), Ty::Bool)
            }
            ("current_tenant_key", []) => {
                self.uses("app/bridgeapp");
                (
                    "bridgeapp.CurrentTenantKey(r)".to_owned(),
                    Ty::Opt(Box::new(Ty::Str)),
                )
            }
            // `$models ?? collect()`: the list, or an empty one (not nil: an empty list is
            // JSON's `[]`).
            ("unwrap_or_default", [Ty::Opt(inner)]) if matches!(**inner, Ty::Models(_)) => {
                let inner = (**inner).clone();
                let go = self.typ(&inner)?;
                let held = if is_plain_name(&a[0].0) {
                    a[0].0.clone()
                } else {
                    self.hold(code(0))
                };
                let t = self.temp();
                self.line(&format!("{t} := {go}{{}}"));
                self.line(&format!("if {held} != nil {{"));
                self.depth += 1;
                self.line(&format!("{t} = *{held}"));
                self.depth -= 1;
                self.line("}");
                (t, inner)
            }
            ("must_some", [Ty::Opt(inner), Ty::Str]) => {
                let inner = (**inner).clone();
                self.uses("app/php");
                let t = self.fallible(format!("php.MustSome({}, {})", code(0), code(1)));
                (t, inner)
            }
            ("must_some", [Ty::OptModel(m), Ty::Str]) => {
                let m = m.clone();
                self.uses("app/php");
                let t = self.fallible(format!("php.MustSome({}, {})", code(0), code(1)));
                (t, Ty::Model(m))
            }
            ("implode", [Ty::Str, Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.Implode({}, {})", code(0), code(1)));
                (t, Ty::Str)
            }
            ("or_else", [Ty::Opt(x), Ty::Opt(y)]) if x == y => {
                let ty = Ty::Opt(x.clone());
                self.uses("app/php");
                (format!("php.OrElse({}, {})", code(0), code(1)), ty)
            }
            ("or_else", [Ty::OptModel(x), Ty::OptModel(y)]) if x == y => {
                let ty = Ty::OptModel(x.clone());
                self.uses("app/php");
                (format!("php.OrElse({}, {})", code(0), code(1)), ty)
            }
            ("json_has", [Ty::Json, Ty::Str]) => {
                self.uses("app/php");
                (format!("php.JSONHas({}, {})", code(0), code(1)), Ty::Bool)
            }
            ("sent", [Ty::Opt(x)]) => {
                let ty = (**x).clone();
                self.uses("app/php");
                (self.fallible(format!("php.Sent({})", code(0))), ty)
            }
            ("json_or", [Ty::Json, Ty::Json]) => {
                self.uses("app/php");
                (format!("php.JSONOr({}, {})", code(0), code(1)), Ty::Json)
            }
            ("json_given", [Ty::Json, Ty::Str, Ty::Json]) => {
                self.uses("app/php");
                (
                    format!("php.JSONGiven({}, {}, {})", code(0), code(1), code(2)),
                    Ty::Json,
                )
            }
            ("json_given_sent", [Ty::Json, Ty::Str, Ty::Json, Ty::Bool]) => {
                self.uses("app/php");
                (
                    format!(
                        "php.JSONGivenSent({}, {}, {}, {})",
                        code(0),
                        code(1),
                        code(2),
                        bare(code(3))
                    ),
                    Ty::Json,
                )
            }
            // A number written to a MySQL column that holds a fraction (php/models.go).
            (
                "decimal_sent" | "opt_decimal_sent" | "float_sent" | "opt_float_sent",
                [Ty::Json, Ty::Int, Ty::Bool],
            ) => {
                self.uses("app/php");
                let (f, base) = match op {
                    "decimal_sent" | "opt_decimal_sent" => ("DecimalSent", Ty::Str),
                    _ => ("FloatSent", Ty::Float),
                };
                let (f, ty) = if op.starts_with("opt_") {
                    (format!("Opt{f}"), Ty::Opt(Box::new(base)))
                } else {
                    (f.to_owned(), base)
                };
                let t = self.fallible(format!(
                    "php.{f}({}, {}, {})",
                    bare(code(0)),
                    code(1),
                    code(2)
                ));
                (t, ty)
            }
            // Rust holds these in a type of their own; the Go model reads a plain number.
            ("sqlite_tiny" | "opt_sqlite_tiny", [Ty::Float]) => (code(0), Ty::Float),
            ("sqlite_tiny" | "opt_sqlite_tiny", [Ty::Opt(v)]) if **v == Ty::Float => {
                (code(0), Ty::Opt(v.clone()))
            }
            ("opt_text_json" | "opt_int_json" | "opt_json", [Ty::Opt(_)]) => {
                self.uses("app/php");
                (format!("php.OptJSON({})", code(0)), Ty::Json)
            }
            ("time_json", [Ty::Time]) => {
                self.uses("app/php");
                (format!("php.CarbonJSON({})", code(0)), Ty::Json)
            }
            // The JSON writer has null for a nil time and Carbon's text for another.
            ("opt_time_json", [Ty::Opt(_)]) => (code(0), Ty::Json),
            ("valid_all", [Ty::Input(_)]) => (format!("{}.Array()", code(0)), Ty::Json),
            ("null_json", []) => ("nil".to_owned(), Ty::Json),
            ("text_empty", [Ty::Str]) => {
                self.uses("app/php");
                (format!("!php.Truthy({})", code(0)), Ty::Bool)
            }
            ("int_empty", [Ty::Int]) => (format!("({} == 0)", code(0)), Ty::Bool),
            ("opt_text_empty", [Ty::Opt(x)]) if **x == Ty::Str => {
                self.uses("app/php");
                (format!("!php.Truthy({})", code(0)), Ty::Bool)
            }
            ("json_empty", [Ty::Json]) => {
                self.uses("app/php");
                (format!("!php.Truthy({})", code(0)), Ty::Bool)
            }
            ("opt_text_or_empty", [Ty::Opt(x)]) if **x == Ty::Str => {
                self.uses("app/php");
                (format!("php.Deref({})", code(0)), Ty::Str)
            }
            ("opt_int_text_or_empty", [Ty::Opt(x)]) if **x == Ty::Int => {
                self.uses("app/php");
                (format!("php.OptIntText({})", code(0)), Ty::Str)
            }
            // A route parameter's text into the handler's `int` parameter (body.rs `route_int`).
            ("route_int", [Ty::Str, Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.RouteInt({}, {})", code(0), code(1)));
                (t, Ty::Int)
            }
            ("opt_route_int", [Ty::Opt(x), Ty::Str]) if **x == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptRouteInt({}, {})", code(0), code(1)));
                (t, Ty::Opt(Box::new(Ty::Int)))
            }
            ("fits_char", [Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.FitsChar({})", code(0)));
                (t, Ty::Str)
            }
            ("opt_fits_char", [Ty::Opt(x)]) if **x == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptFitsChar({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Str)))
            }
            ("fits_decimal", [Ty::Float, Ty::Int]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.FitsDecimal({}, {})", code(0), code(1)));
                (t, Ty::Float)
            }
            ("opt_fits_decimal", [Ty::Opt(x), Ty::Int]) if **x == Ty::Float => {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptFitsDecimal({}, {})", code(0), code(1)));
                (t, Ty::Opt(Box::new(Ty::Float)))
            }
            ("opt_float_text", [Ty::Opt(x)]) if **x == Ty::Float => {
                self.uses("app/php");
                (format!("php.Str(php.OptJSON({}))", code(0)), Ty::Str)
            }
            ("float_text", [Ty::Float]) => {
                self.uses("app/php");
                (format!("php.Str({})", code(0)), Ty::Str)
            }
            ("json_text", [Ty::Json]) => {
                self.uses("app/php");
                (format!("php.JSONText({})", code(0)), Ty::Str)
            }
            ("trans_text", [Ty::Json]) => {
                self.uses("app/php");
                (format!("php.LineText({})", bare(code(0))), Ty::Str)
            }
            ("plain_text", [Ty::Json]) => {
                self.uses("app/php");
                (format!("php.Str({})", bare(code(0))), Ty::Str)
            }
            ("json_is_null", [Ty::Json]) => (format!("({} == nil)", code(0)), Ty::Bool),
            ("identical_json", [Ty::Json, Ty::Json]) => {
                self.uses("app/php");
                (format!("php.Identical({}, {})", code(0), code(1)), Ty::Bool)
            }
            ("in_array_strict", [Ty::Json, Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.InArrayStrict({}, {})", code(0), code(1)));
                (t, Ty::Bool)
            }
            ("context_ip", []) => {
                self.uses("app/php");
                ("php.Ptr(r.IP())".to_owned(), Ty::Opt(Box::new(Ty::Str)))
            }
            // `config('file.key')` in a handler or an app function: the services' config, read for
            // this request (its Rt, as phprt.CatchIn(r, ..) gives the services), so a replayed
            // request's keys apply here as they do in the services.
            ("config_json", [Ty::Str]) if !self.cx.app.services.is_empty() => {
                self.uses("app/phprt");
                (
                    format!(
                        "phprt.ToJSON(phprt.Config(phprt.NewRt(r), {}, nil))",
                        code(0)
                    ),
                    Ty::Json,
                )
            }
            ("page_array", [Ty::Json, _, Ty::Models(_)]) => {
                self.uses("app/php");
                (
                    format!("php.PageArray({}, {}, len({}))", code(0), code(1), code(2)),
                    Ty::Json,
                )
            }
            ("page_resource" | "page_view", [Ty::Json, _, Ty::Models(_)]) => {
                self.uses("app/php");
                let f = if op == "page_view" {
                    "PageView"
                } else {
                    "PageResource"
                };
                (
                    format!("php.{f}({}, {}, len({}))", code(0), code(1), code(2)),
                    Ty::Json,
                )
            }
            ("int_passed", [Ty::Int, Ty::Int, Ty::Str, Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!(
                    "php.IntPassed({}, {}, {}, {})",
                    code(0),
                    code(1),
                    code(2),
                    code(3)
                ));
                (t, Ty::Int)
            }
            // Text or an array value compared with an integer column, as the database takes it.
            ("int_key", [Ty::Str | Ty::Opt(_) | Ty::Json, Ty::Int, Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!(
                    "php.IntKey(r, {}, {}, {})",
                    code(0),
                    code(1),
                    code(2)
                ));
                (t, Ty::Json)
            }
            // The text PHP casts a `string` key to.
            ("key_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.KeyText({})", code(0)));
                (t, Ty::Json)
            }
            // A case of a column's enum: the value PHP binds.
            ("enum_case", [Ty::Str, Ty::Str, Ty::Str]) => (code(2), Ty::Str),
            ("text_int_key", [Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.TextIntKey({})", code(0)));
                (t, Ty::Int)
            }
            ("where_opt_int_text", [Ty::Opt(x)]) if **x == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.WhereOptIntText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Int)))
            }
            // `null` into an optional slot (a model or a value): nil.
            ("none", []) => ("nil".to_owned(), Ty::Null),
            // Where the value is already the target's type, the conversion is the value.
            ("opt_text_or_empty", [Ty::Str]) => (code(0), Ty::Str),
            ("opt_json", [Ty::Json]) => (code(0), Ty::Json),
            ("json_int", [Ty::Json]) => {
                self.uses("app/php");
                (format!("php.JSONInt({})", code(0)), Ty::Int)
            }
            ("json_get_key", [Ty::Json, Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.JSONGetKey({}, {})", code(0), code(1)));
                (t, Ty::Json)
            }
            ("strict_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.StrictText({})", code(0)));
                (t, Ty::Str)
            }
            ("strict_opt_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.StrictOptText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Str)))
            }
            ("loose_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.LooseText({})", code(0)));
                (t, Ty::Str)
            }
            ("loose_opt_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.LooseOptText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Str)))
            }
            ("bind_opt_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.BindOptText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Str)))
            }
            // `$request->input('key')` as an array value, and written straight into a column.
            ("sent_value", [Ty::Opt(v)]) if **v == Ty::Json => {
                self.uses("app/php");
                (format!("php.SentValue({})", code(0)), Ty::Json)
            }
            // `$request->input('key', $default)`: the default only without the key.
            ("sent_or", [Ty::Opt(v), Ty::Str]) if **v == Ty::Json => {
                self.uses("app/php");
                (format!("php.SentOr({}, {})", code(0), code(1)), Ty::Json)
            }
            ("sent_or_int", [Ty::Opt(v), Ty::Int]) if **v == Ty::Json => {
                self.uses("app/php");
                (
                    format!("php.SentOr({}, int64({}))", code(0), code(1)),
                    Ty::Json,
                )
            }
            ("sent_or_list", [Ty::Opt(v)]) if **v == Ty::Json => {
                self.uses("app/php");
                (format!("php.SentOr({}, []any{{}})", code(0)), Ty::Json)
            }
            // PHP's truthiness of a text that may be null.
            ("opt_text_truthy", [Ty::Opt(v)]) if **v == Ty::Str => {
                self.uses("app/php");
                (format!("php.Truthy({})", code(0)), Ty::Bool)
            }
            ("input_text_or", [Ty::Opt(v), Ty::Str]) if **v == Ty::Json => {
                self.uses("app/php");
                let t = self.fallible(format!("php.InputTextOr({}, {})", code(0), code(1)));
                (t, Ty::Opt(Box::new(Ty::Str)))
            }
            (
                "sent_int" | "sent_opt_int" | "sent_text" | "sent_opt_text" | "sent_bool"
                | "sent_opt_bool",
                [Ty::Json, Ty::Bool],
            ) => {
                self.uses("app/php");
                let (name, ty) = match op {
                    "sent_int" => ("SentInt", Ty::Int),
                    "sent_opt_int" => ("SentOptInt", Ty::Opt(Box::new(Ty::Int))),
                    "sent_text" => ("SentText", Ty::Str),
                    "sent_opt_text" => ("SentOptText", Ty::Opt(Box::new(Ty::Str))),
                    "sent_bool" => ("SentBool", Ty::Bool),
                    _ => ("SentOptBool", Ty::Opt(Box::new(Ty::Bool))),
                };
                let t = self.fallible(format!("php.{name}({}, {})", code(0), code(1)));
                (t, ty)
            }
            ("bind_text", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.BindText({})", code(0)));
                (t, Ty::Str)
            }
            // `$model->field` where the model may be null: PHP's warning when it is.
            ("must", [Ty::OptModel(m), Ty::Str]) => {
                let m = m.clone();
                self.uses("app/php");
                let t = self.fallible(format!("php.Must({}, {})", code(0), code(1)));
                (format!("(*{t})"), Ty::Model(m))
            }
            // `$request->integer('key', $default)`: the default without the key, else intval().
            ("input_integer", [Ty::Opt(v), Ty::Int]) if **v == Ty::Json => {
                self.uses("app/php");
                (
                    format!("php.InputInteger({}, {})", code(0), code(1)),
                    Ty::Int,
                )
            }
            ("json_float", [Ty::Json]) => {
                self.uses("app/php");
                (format!("php.JSONFloat({})", bare(code(0))), Ty::Float)
            }
            ("input_float", [Ty::Opt(v)]) if **v == Ty::Json => {
                self.uses("app/php");
                (format!("php.InputFloat({})", bare(code(0))), Ty::Float)
            }
            // `$request->filled('key')`.
            ("input_filled", [Ty::Opt(v)]) if **v == Ty::Json => {
                self.uses("app/php");
                (format!("php.InputFilled({})", code(0)), Ty::Bool)
            }
            // `$request->boolean('key')` (Cognate's `filter_bool` of the input as text).
            // A list or an object is false there, not an untranslated text.
            ("filter_bool", [Ty::Opt(v)]) if **v == Ty::Str => {
                self.uses("app/php");
                let text = code(0).replacen("php.InputText(", "php.InputScalar(", 1);
                (format!("php.FilterBool({text})"), Ty::Bool)
            }
            // Text written to a date column: Eloquent's fromDateTime() (php.DateFromText); a
            // form only strtotime() reads answers 501 there (Cognate's runtime gap).
            ("date_from_text", [Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.DateFromText({})", code(0)));
                (t, Ty::Time)
            }
            ("opt_date_from_text", [Ty::Opt(v)]) if **v == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptDateFromText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Time)))
            }
            // Text written to (or compared with) a time column without a date cast, where the
            // time table proves the bytes (php.UncastTimeText). The second argument names the
            // driver the generator read the column on: the Go app opens only that one.
            ("uncast_time_text", [Ty::Str, Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.UncastTimeText({})", code(0)));
                (t, Ty::Time)
            }
            ("opt_uncast_time_text", [Ty::Opt(v), Ty::Str]) if **v == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptUncastTimeText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Time)))
            }
            // A MySQL DATE column keeps the day of the text Eloquent stores.
            ("date_cast_from_text", [Ty::Str])
                if self.cx.app.driver == cognate_gen::ir::Driver::MySql =>
            {
                self.uses("app/php");
                let t = self.fallible(format!("php.DayFromText({})", code(0)));
                (t, Ty::Time)
            }
            ("opt_date_cast_from_text", [Ty::Opt(v)])
                if **v == Ty::Str && self.cx.app.driver == cognate_gen::ir::Driver::MySql =>
            {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptDayFromText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Time)))
            }
            ("int_from_text", [Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.IntFromText({})", code(0)));
                (t, Ty::Int)
            }
            ("opt_int_from_text", [Ty::Opt(v)]) if **v == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.OptIntFromText({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Int)))
            }
            // An array value bound to an integer column, as PHP binds it (php.BindInt).
            ("bind_int", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.BindInt({})", code(0)));
                (t, Ty::Int)
            }
            ("bind_opt_int", [Ty::Json]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.BindOptInt({})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Int)))
            }
            ("random_hex", [Ty::Int]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.RandomHex({})", code(0)));
                (t, Ty::Str)
            }
            // Reading an `encrypted` cast: Crypt::decryptString() with the app key (a payload it
            // can't open fails closed, php/casts.go).
            ("decrypt", [Ty::Str]) => {
                self.uses("app/php");
                let t = self.fallible(format!("php.Decrypt(r, {})", code(0)));
                (t, Ty::Str)
            }
            ("decrypt_opt", [Ty::Opt(v)]) if **v == Ty::Str => {
                self.uses("app/php");
                let t = self.fallible(format!("php.DecryptOpt(r, {})", code(0)));
                (t, Ty::Opt(Box::new(Ty::Str)))
            }
            // `ValidationException::withMessages([..])`: the fields and messages in order.
            ("validation_error", texts) if texts.iter().all(|t| **t == Ty::Str) => {
                self.uses("app/php");
                let pairs: Vec<String> = (0..a.len()).map(code).collect();
                (
                    format!("php.WithMessages({})", pairs.join(", ")),
                    Ty::Exc("Illuminate\\Validation\\ValidationException".to_owned()),
                )
            }
            // A `hashed` column read: the Go model holds the hash's text already.
            ("hash_text", [Ty::Str]) => (code(0), Ty::Str),
            ("hash_text_opt", [Ty::Opt(v)]) if **v == Ty::Str => {
                (code(0), Ty::Opt(Box::new(Ty::Str)))
            }
            _ => {
                return unsupported(
                    format!("the PHP runtime operation `{op}` (AppE::Php)"),
                    format!("{types:?}"),
                );
            }
        })
    }

    /// A value converted into a column's type before a write (`AppE::Column`, Cognate's
    /// `column`): 2- and 4-byte integers checked against their range and UUIDs against their
    /// form (the database's errors in PHP), times without their fraction; text into an
    /// `encrypted` cast encrypted (`php.Encrypt`) and into a `hashed` one hashed
    /// (`php.HashedCast`), as the Rust target writes them; a value for a nullable column as a
    /// pointer.
    fn column(&mut self, value: &E, col: &ColTy) -> R<(String, Ty)> {
        // The `encrypted` cast of another type than text (`encrypted:array`, ...) isn't
        // rendered: PHP serializes it first.
        if col.encrypted && col.ty != FieldType::Text {
            return unsupported(
                "a write to an encrypted or hashed column",
                format!("{:?}", col.ty),
            );
        }
        let Some(base) = column_ty(&col.ty) else {
            return unsupported("a write to a column of this type", format!("{:?}", col.ty));
        };
        let (code, vt) = self.expr(value)?;
        let code = bare(code);
        self.uses("app/php");
        if col.from_opt {
            if vt == Ty::Null {
                return Ok(("nil".to_owned(), Ty::Opt(Box::new(base))));
            }
            if vt != Ty::Opt(Box::new(base.clone())) {
                return unsupported(
                    "a nullable value of another type written to a column",
                    format!("{vt:?} -> {:?}", col.ty),
                );
            }
            let out = match col.ty {
                FieldType::Text if col.encrypted => {
                    self.fallible(format!("php.EncryptOpt(r, {code})"))
                }
                FieldType::PasswordHash => self.fallible(format!("php.HashedCastOpt(r, {code})")),
                FieldType::I32 => self.fallible(format!("php.OptToI32({code})")),
                FieldType::I16 => self.fallible(format!("php.OptToI16({code})")),
                FieldType::Uuid => self.fallible(format!("php.OptToUUID({code})")),
                FieldType::Timestamp | FieldType::DateTime | FieldType::Date => {
                    format!("php.OptDBTime({code})")
                }
                _ => code,
            };
            return Ok((out, Ty::Opt(Box::new(base))));
        }
        if vt != base {
            return unsupported(
                "a value of another type written to a column",
                format!("{vt:?} -> {:?}", col.ty),
            );
        }
        let out = match col.ty {
            FieldType::Text if col.encrypted => self.fallible(format!("php.Encrypt(r, {code})")),
            FieldType::PasswordHash => self.fallible(format!("php.HashedCast(r, {code})")),
            FieldType::I32 => self.fallible(format!("php.ToI32({code})")),
            FieldType::I16 => self.fallible(format!("php.ToI16({code})")),
            FieldType::Uuid => self.fallible(format!("php.ToUUID({code})")),
            FieldType::Timestamp | FieldType::DateTime | FieldType::Date => {
                format!("php.DBTime({code})")
            }
            _ => code,
        };
        if col.nullable {
            Ok((format!("php.Ptr({out})"), Ty::Opt(Box::new(base))))
        } else {
            Ok((out, base))
        }
    }

    /// A value written to the attribute `field` of `m` (an `AppE::Column`, or any value): a
    /// JSON column's by `json_column`, which names the model and the attribute as PHP's error
    /// does, only for an `array` or `json` cast (`plain_json`); any other by `expr` (`column()`).
    fn field_value(&mut self, m: &Model, field: &str, v: &E) -> R<(String, Ty)> {
        if let Some(f) = m.fields.iter().find(|f| f.name == field)
            && f.ty == FieldType::Json
            && !plain_json(f)
        {
            return unsupported(JSON_CAST_WRITE, json_cast_evidence(m, f));
        }
        if let E::App(a) = v
            && let AppE::Column { value, col } = &**a
            && col.ty == FieldType::Json
            && !col.encrypted
        {
            return self.json_column(value, col, &m.class, &model_column(m, field));
        }
        self.expr(v)
    }

    /// A value written to a JSON column, as Eloquent's `array` cast sets it
    /// (castAttributeAsJson(): json_encode() with no flags, so `\/` and `\uXXXX`; null stays
    /// null; a value json_encode() refuses is Laravel's JsonEncodingException), in the
    /// column's form: text (php.JSONCast), a pointer to it for a nullable column
    /// (php.JSONCastPtr); `field_value` lets only an `array` or `json` cast through. Text, a
    /// number, a boolean or a time isn't rendered yet: the IR hands it over already converted
    /// (E::ToJson, the `*_json` ops), and json_encode() of each, Carbon's jsonSerialize() for
    /// a time, isn't recorded against PHP here.
    fn json_column(&mut self, value: &E, col: &ColTy, class: &str, key: &str) -> R<(String, Ty)> {
        let scalar = match value {
            E::ToJson(_) => true,
            E::App(a) => matches!(
                &**a,
                AppE::Php {
                    op: "opt_text_json"
                        | "opt_int_json"
                        | "opt_time_json"
                        | "opt_json"
                        | "time_json",
                    ..
                }
            ),
            _ => false,
        };
        if scalar {
            return unsupported(
                "text, a number, a boolean or a time written to a JSON column",
                format!("{class}::{key}"),
            );
        }
        let (code, vt) = self.expr(value)?;
        let out = if col.nullable {
            Ty::Opt(Box::new(Ty::Str))
        } else {
            Ty::Str
        };
        match vt {
            Ty::Null if col.nullable => return Ok(("nil".to_owned(), out)),
            Ty::Json => {}
            other => {
                return unsupported(
                    "a value of another type written to a JSON column",
                    format!("{class}::{key}: {other:?}"),
                );
            }
        }
        self.uses("app/php");
        let cast = if col.nullable {
            "JSONCastPtr"
        } else {
            "JSONCast"
        };
        let t = self.fallible(format!(
            "php.{cast}({}, {}, {})",
            bare(code),
            quote(class),
            quote(key)
        ));
        Ok((t, out))
    }

    /// Carbon on a point in time (`AppE::Clock`, Cognate's body_carbon.rs): format(),
    /// isPast()/isFuture(), the month and day shifts, the comparisons and the differences, as
    /// PHP computes them in the app's zone (`php/carbon.go`).
    fn clock(&mut self, op: &str, args: &[E]) -> R<(String, Ty)> {
        if let ("format", [at, E::Str(f)]) = (op, args) {
            // Only the letters php.CarbonFormat writes; `\` takes the next character.
            let mut escaped = false;
            for c in f.chars() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c.is_ascii_alphabetic() && !CARBON_FORMAT_LETTERS.contains(c) {
                    return unsupported(
                        "a date format letter the Go runtime doesn't write",
                        format!("`{c}` in `{f}`"),
                    );
                }
            }
            if escaped {
                return unsupported("a date format that ends in `\\`", format!("`{f}`"));
            }
            let (code, ty) = self.expr(at)?;
            if ty != Ty::Time {
                return unsupported("format() of a value of this type", format!("{ty:?}"));
            }
            self.uses("app/php");
            return Ok((
                format!("php.CarbonFormat({}, {})", bare(code), quote(f)),
                Ty::Str,
            ));
        }
        let mut a = Vec::new();
        for x in args {
            a.push(self.expr(x)?);
        }
        let types: Vec<&Ty> = a.iter().map(|(_, t)| t).collect();
        let code = |i: usize| bare(a[i].0.clone());
        self.uses("app/php");
        Ok(match (op, types.as_slice()) {
            ("is_past", [Ty::Time]) => (format!("php.CarbonIsPast(r, {})", code(0)), Ty::Bool),
            ("is_future", [Ty::Time]) => (format!("php.CarbonIsFuture(r, {})", code(0)), Ty::Bool),
            ("add_months" | "sub_months" | "add_days" | "sub_days", [Ty::Time, Ty::Int]) => {
                let f = match op {
                    "add_months" => "CarbonAddMonths",
                    "sub_months" => "CarbonSubMonths",
                    "add_days" => "CarbonAddDays",
                    _ => "CarbonSubDays",
                };
                let t = self.fallible(format!("php.{f}({}, {})", code(0), code(1)));
                (t, Ty::Time)
            }
            ("lt" | "gt" | "lte" | "gte", [Ty::Time, Ty::Time]) => {
                let f = match op {
                    "lt" => "CarbonLt",
                    "gt" => "CarbonGt",
                    "lte" => "CarbonLte",
                    _ => "CarbonGte",
                };
                (format!("php.{f}({}, {})", code(0), code(1)), Ty::Bool)
            }
            ("diff_in_months" | "diff_in_days", [Ty::Time, Ty::Time]) => {
                let f = if op == "diff_in_months" {
                    "CarbonDiffInMonths"
                } else {
                    "CarbonDiffInDays"
                };
                let t = self.fallible(format!("php.{f}({}, {})", code(0), code(1)));
                (t, Ty::Float)
            }
            _ => {
                return unsupported(
                    "Carbon on a point in time of this kind (AppE::Clock)",
                    format!("{op} {types:?}"),
                );
            }
        })
    }

    /// Models as a JSON list, each as `body` shows it (`AppE::MapModels`).
    fn map_models(&mut self, list: &E, var: &str, body: &E) -> R<(String, Ty)> {
        let (code, ty) = self.expr(list)?;
        let Ty::Models(model) = ty else {
            return unsupported("a list of something other than models", format!("{ty:?}"));
        };
        let out = self.temp();
        self.line(&format!("{out} := []any{{}}"));
        self.line(&format!("for _, {} := range {code} {{", local(var)));
        self.push_scope(BTreeMap::new());
        self.declare(var, Ty::Model(model));
        self.depth += 1;
        let item = self.json_value(body);
        if let Ok(item) = &item {
            self.line(&format!("{out} = append({out}, {item})"));
        }
        self.depth -= 1;
        self.pop_scope();
        item?;
        self.line("}");
        Ok((out, Ty::Json))
    }

    /// A model, or a list of them, with the relations a view reads on it (`AppE::ViewLoad`).
    fn view_load(
        &mut self,
        value: &E,
        many: bool,
        paths: &[LoadPath],
        clauses: &[(LoadPath, AppQuery)],
    ) -> R<(String, Ty)> {
        let (v, ty) = self.expr(value)?;
        if !matches!((&ty, many), (Ty::Model(_), false) | (Ty::Models(_), true)) {
            return unsupported(
                "relations a view reads on a value of this type",
                format!("{ty:?}"),
            );
        }
        let mut names = Vec::new();
        let mut steps = Vec::new();
        for path in paths {
            for (model, field) in path {
                let m = self.model(model)?;
                let Some(rel) = m
                    .relations
                    .iter()
                    .find(|x| &x.field == field)
                    .filter(|x| super::models::viewable(x))
                else {
                    return unsupported(
                        "loading a relation of this kind",
                        format!("{}::{field}", m.class),
                    );
                };
                self.tiny_json(&Ty::Model(rel.target.clone()));
            }
            let fields: Vec<&str> = path.iter().map(|(_, f)| f.as_str()).collect();
            names.push(quote(&fields.join(".")));
            steps.push(path.iter().map(|(_, f)| (f.clone(), pascal(f))).collect());
        }
        self.uses("app/php");
        let marks = names.join(", ");
        let mut held = bare(v).to_owned();
        // A relation whose query has an order or a condition, before those read through it.
        let mut clauses: Vec<_> = clauses.iter().collect();
        clauses.sort_by_key(|(path, _)| path.len());
        for (path, q) in &clauses {
            let m = self.model(&q.model)?;
            let chain = self.builder_clauses(m, q)?;
            let steps: Vec<&str> = path.iter().map(|(_, f)| f.as_str()).collect();
            self.uses("go.laravel.com/model");
            self.uses("app/models");
            let call = if many { "LoadManyWhere" } else { "LoadWhere" };
            let added = self.query_closure(&q.model, &chain);
            held = self.fallible(format!(
                "php.{call}(r, {held}, {}, {added})",
                quote(&steps.join("."))
            ));
        }
        let whole = |p: &LoadPath| clauses.iter().any(|(c, _)| c == p);
        let plain: Vec<&str> = paths
            .iter()
            .zip(&names)
            .filter(|(p, _)| !whole(p))
            .map(|(_, n)| n.as_str())
            .collect();
        let t = if plain.is_empty() {
            held
        } else {
            let call = if many {
                "LoadManyMissing"
            } else {
                "LoadMissing"
            };
            self.fallible(format!("php.{call}(r, {held}, {})", plain.join(", ")))
        };
        for l in mark_lines(&t, if many { "rows" } else { "val" }, &marks, &steps) {
            self.line(&l);
        }
        Ok((t, ty))
    }

    /// A relation an eager load (`with()`) filled, read (`AppE::Loaded`, Cognate v0.11): the
    /// relation field Laravel Go's `With` filled (models.rs). PHP hands out the object the
    /// parent holds, and so does the Go pointer (a belongs-to or has-one, nil when there is
    /// none) or slice (a has-many). On a model that may be null (`?->`): nil when it is.
    fn loaded(&mut self, of: &E, of_optional: bool, field: &str, many: bool) -> R<(String, Ty)> {
        let (code, ty) = self.expr(of)?;
        let source = match (&ty, of_optional) {
            (Ty::Model(m), false) | (Ty::OptModel(m), true) => self.model(m)?,
            _ => {
                return unsupported(
                    "a loaded relation read on a value of this type",
                    format!("{ty:?}"),
                );
            }
        };
        let Some(rel) = source.relations.iter().find(|r| r.field == field) else {
            return unsupported(
                "a relation the IR doesn't list",
                format!("{}::{field}", source.class),
            );
        };
        if !super::models::viewable(rel) || many != (rel.kind == RelationKind::HasMany) {
            return unsupported(
                "reading a loaded relation of this kind",
                format!("{}::{field}", source.class),
            );
        }
        let target = rel.target.clone();
        self.model(&target)?;
        let go_field = pascal(field);
        let read = if many {
            Ty::Models(target)
        } else {
            Ty::OptModel(target)
        };
        if !of_optional {
            return Ok((format!("{code}.{go_field}"), read));
        }
        let ty = if many { Ty::Opt(Box::new(read)) } else { read };
        let go = self.typ(&ty)?;
        let held = if is_plain_name(&code) {
            code
        } else {
            self.hold(bare(code))
        };
        let t = self.temp();
        self.line(&format!("var {t} {go}"));
        self.line(&format!("if {held} != nil {{"));
        self.depth += 1;
        if many {
            let list = self.temp();
            self.line(&format!("{list} := {held}.{go_field}"));
            self.line(&format!("{t} = &{list}"));
        } else {
            self.line(&format!("{t} = {held}.{go_field}"));
        }
        self.depth -= 1;
        self.line("}");
        Ok((t, ty))
    }

    /// `$post->author` (belongs-to) or `$book->cover` (has-one) read as a query: the related
    /// model, nil when there is none (or when the model it is read on is).
    #[allow(clippy::too_many_arguments)]
    fn related(
        &mut self,
        of: &E,
        of_optional: bool,
        target: &str,
        kind: &RelationKind,
        fk: &str,
        fk_nullable: bool,
        other: &str,
    ) -> R<(String, Ty)> {
        let (code, ty) = self.expr(of)?;
        let source = match (&ty, of_optional) {
            (Ty::Model(m), false) | (Ty::OptModel(m), true) => self.model(m)?,
            _ => {
                return unsupported("a relation read on a value of this type", format!("{ty:?}"));
            }
        };
        let target_model = self.model(target)?;
        let held = if is_plain_name(&code) {
            code
        } else {
            self.hold(bare(code))
        };
        let t = self.temp();
        self.uses("app/php");
        self.uses("app/models");
        self.uses("go.laravel.com/model");
        self.line(&format!("var {t} *models.{target}"));
        let mut opened = 0;
        if of_optional {
            self.line(&format!("if {held} != nil {{"));
            self.depth += 1;
            opened += 1;
        }
        let (column, value) = match kind {
            RelationKind::BelongsTo => {
                self.check_tiny(source, fk, &held);
                let value = format!("{held}.{}", model_field(source, fk));
                let value = if fk_nullable {
                    self.line(&format!("if {value} != nil {{"));
                    self.depth += 1;
                    opened += 1;
                    format!("*{value}")
                } else {
                    value
                };
                (model_column(target_model, other), value)
            }
            RelationKind::HasOne => {
                self.check_tiny(source, other, &held);
                (
                    model_column(target_model, fk),
                    format!("{held}.{}", model_field(source, other)),
                )
            }
            other_kind => {
                return unsupported("a relation read of this kind", format!("{other_kind:?}"));
            }
        };
        let found = self.fallible(format!(
            "php.First(r, model.Query[models.{target}]().Where({}, \"=\", {value}){})",
            quote(&column),
            if target_model.soft {
                r#".WhereNull("deleted_at")"#
            } else {
                ""
            }
        ));
        self.line(&format!("{t} = {found}"));
        for _ in 0..opened {
            self.depth -= 1;
            self.line("}");
        }
        Ok((t, Ty::OptModel(target.to_owned())))
    }

    /// A value as an array value (Cognate's `json`): text, numbers, booleans and arrays as they
    /// are, a nullable value as null or its value, a time as Carbon's JSON, a model as its
    /// toArray().
    fn json_of(&mut self, code: String, ty: &Ty) -> R<String> {
        self.tiny_json(ty);
        let code = bare(code);
        Ok(match ty {
            Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::Json | Ty::Null => code,
            Ty::Opt(inner) if matches!(**inner, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) => {
                self.uses("app/php");
                format!("php.OptJSON({code})")
            }
            Ty::Time => {
                self.uses("app/php");
                format!("php.CarbonJSON({code})")
            }
            Ty::Model(_) => format!("{code}.PHPArray()"),
            // The array $request->validate() returned.
            Ty::Input(_) => format!("{code}.Array()"),
            other => {
                return unsupported("a value of this type in an array", format!("{other:?}"));
            }
        })
    }

    /// `count()`, `isEmpty()` and `isNotEmpty()` of a list of models.
    fn coll_size(&mut self, c: &cognate_gen::body::loops::CollE) -> R<(String, Ty)> {
        use cognate_gen::body::loops::CollE;
        let (CollE::Count(list) | CollE::IsEmpty(list) | CollE::IsNotEmpty(list)) = c;
        let (code, ty) = self.expr(list)?;
        if !matches!(ty, Ty::Models(_)) {
            return unsupported(
                "the size of a collection that isn't a list of models",
                format!("{ty:?}"),
            );
        }
        let code = bare(code);
        Ok(match c {
            CollE::Count(_) => (format!("int64(len({code}))"), Ty::Int),
            CollE::IsEmpty(_) => (format!("(len({code}) == 0)"), Ty::Bool),
            CollE::IsNotEmpty(_) => (format!("(len({code}) != 0)"), Ty::Bool),
        })
    }

    /// Laravel's collection methods (`AppE::ModelColl`, Cognate's body_coll.rs) on array values
    /// and on lists of models whose keys are still 0..n.
    fn coll(&mut self, op: &cognate_gen::body::coll::CollOp) -> R<(String, Ty)> {
        use cognate_gen::body::coll::CollOp;
        let json_arg = |g: &mut Self, v: &E| -> R<String> {
            let (code, ty) = g.expr(v)?;
            if ty != Ty::Json {
                return unsupported(
                    "a collection method on a value that isn't an array",
                    format!("{ty:?}"),
                );
            }
            g.uses("app/php");
            Ok(bare(code))
        };
        Ok(match op {
            CollOp::JsonFilter(v) => {
                let c = json_arg(self, v)?;
                (self.fallible(format!("php.CollFilter({c})")), Ty::Json)
            }
            CollOp::JsonTake(v, n) => {
                let c = json_arg(self, v)?;
                (self.fallible(format!("php.CollTake({c}, {n})")), Ty::Json)
            }
            CollOp::JsonValues(v) => {
                let c = json_arg(self, v)?;
                (self.fallible(format!("php.CollValues({c})")), Ty::Json)
            }
            CollOp::JsonCount(v) => {
                let c = json_arg(self, v)?;
                (self.fallible(format!("php.CollCount({c})")), Ty::Int)
            }
            CollOp::JsonUnique(v) => {
                let c = json_arg(self, v)?;
                (self.fallible(format!("php.CollUnique({c})")), Ty::Json)
            }
            CollOp::JsonMap {
                list,
                var,
                key_var,
                item,
                body,
            } => {
                let c = json_arg(self, list)?;
                let entries = self.fallible(format!("php.ForeachEntries({c})"));
                let out = self.temp();
                let e = self.temp();
                self.line(&format!("var {out} []php.Entry"));
                self.line(&format!("for _, {e} := range {entries} {{"));
                self.depth += 1;
                self.push_scope(BTreeMap::new());
                let result = (|| -> R<()> {
                    let v = local(var);
                    if *item == "str" {
                        let t = self.fallible(format!("php.StrictText({e}.Value)"));
                        self.line(&format!("{v} := {t}"));
                        self.declare(var, Ty::Str);
                    } else {
                        self.line(&format!("{v} := {e}.Value"));
                        self.declare(var, Ty::Json);
                    }
                    self.line(&format!("_ = {v}"));
                    if let Some(k) = key_var {
                        let kv = local(k);
                        self.line(&format!("{kv} := {e}.Key"));
                        self.line(&format!("_ = {kv}"));
                        self.declare(k, Ty::Json);
                    }
                    let (bc, bt) = self.expr(body)?;
                    let j = self.json_of(bc, &bt)?;
                    self.line(&format!(
                        "{out} = append({out}, php.Entry{{Key: {e}.Key, Value: {j}}})"
                    ));
                    Ok(())
                })();
                self.pop_scope();
                self.depth -= 1;
                result?;
                self.line("}");
                (format!("php.KeyedArray({out})"), Ty::Json)
            }
            CollOp::Map {
                list,
                keyed: false,
                var,
                key_var,
                body,
            } => {
                let out = self.temp();
                self.models_loop(
                    list,
                    var,
                    key_var.as_deref(),
                    &format!("var {out} []php.Entry"),
                    |g, i, j| {
                        g.line(&format!(
                            "{out} = append({out}, php.Entry{{Key: int64({i}), Value: {j}}})"
                        ));
                    },
                    |g| {
                        let (code, ty) = g.expr(body)?;
                        g.json_of(code, &ty)
                    },
                )?;
                (format!("php.KeyedArray({out})"), Ty::Json)
            }
            CollOp::MapBlock {
                list,
                keyed: false,
                var,
                key_var,
                body,
                ret,
                falls_through,
                value,
            } => {
                let out = self.temp();
                self.models_loop(
                    list,
                    var,
                    key_var.as_deref(),
                    &format!("var {out} []php.Entry"),
                    |g, i, j| {
                        g.line(&format!(
                            "{out} = append({out}, php.Entry{{Key: int64({i}), Value: {j}}})"
                        ));
                    },
                    |g| {
                        let v = g.callback(body, ret, *falls_through)?;
                        g.narrow("cognate_v", ret.clone(), v);
                        let (code, ty) = g.expr(value)?;
                        g.json_of(code, &ty)
                    },
                )?;
                (format!("php.KeyedArray({out})"), Ty::Json)
            }
            CollOp::FlatMap {
                list,
                keyed: false,
                var,
                key_var,
                body,
            } => {
                let out = self.temp();
                self.models_loop(
                    list,
                    var,
                    key_var.as_deref(),
                    &format!("var {out} []any"),
                    |g, _, j| {
                        g.line(&format!("{out} = append({out}, {j})"));
                    },
                    |g| {
                        let (code, ty) = g.expr(body)?;
                        g.json_of(code, &ty)
                    },
                )?;
                (self.fallible(format!("php.CollCollapse({out})")), Ty::Json)
            }
            CollOp::Filter {
                list,
                keyed,
                var,
                key_var,
                cond,
            } => {
                let m = self.models_of(list, *keyed)?;
                let out = self.temp();
                let item = Self::keyed_item(&m.1);
                self.line(&format!("var {out} []{item}"));
                self.each_model(&m, var, key_var.as_deref(), |g, key, model| {
                    let keep =
                        format!("{out} = append({out}, {item}{{Key: {key}, Item: {model}}})");
                    let Some(cond) = cond else {
                        g.line(&keep);
                        return Ok(());
                    };
                    let (code, ty) = g.expr(cond)?;
                    let code = bare(g.as_bool(code, &ty));
                    g.line(&format!("if {code} {{"));
                    g.line(&format!("\t{keep}"));
                    g.line("}");
                    Ok(())
                })?;
                (out, Ty::KeyedModels(m.1))
            }
            CollOp::KeyBy {
                list,
                keyed,
                var,
                key,
            } => {
                let m = self.models_of(list, *keyed)?;
                let out = self.temp();
                let item = Self::keyed_item(&m.1);
                self.line(&format!("var {out} []{item}"));
                self.each_model(&m, var, None, |g, _, model| {
                    let key = g.json_value(key)?;
                    g.line(&format!(
                        "{out} = append({out}, {item}{{Key: {key}, Item: {model}}})"
                    ));
                    Ok(())
                })?;
                (
                    self.fallible(format!("php.KeyBy({out})")),
                    Ty::KeyedModels(m.1),
                )
            }
            CollOp::Values { list } => {
                let (code, m, _) = self.models_of(list, true)?;
                (format!("php.KeyedValues({code})"), Ty::Models(m))
            }
            CollOp::Get { list, key } => {
                let (code, m, _) = self.models_of(list, true)?;
                let key = self.json_value(key)?;
                (
                    self.fallible(format!("php.KeyedGet({code}, {key})")),
                    Ty::OptModel(m),
                )
            }
            CollOp::First { list, keyed: false } => {
                let (code, ty) = self.expr(list)?;
                let Ty::Models(m) = ty else {
                    return unsupported(
                        "first() of a value that isn't a list of models",
                        format!("{ty:?}"),
                    );
                };
                self.uses("app/php");
                (format!("php.FirstOf({})", bare(code)), Ty::OptModel(m))
            }
            other => {
                return unsupported(
                    "a collection method of this kind (map(), first() or take() of keyed models)",
                    describe_dbg(other),
                );
            }
        })
    }

    /// `new X(..)` of one of the app's exceptions. A property that keeps the message's own value
    /// (`parent::__construct($message)`) takes it as it was evaluated, once.
    fn new_exception(
        &mut self,
        classes: &[String],
        message: &E,
        props: &[(String, E)],
    ) -> R<(String, Ty)> {
        let (code, ty) = self.expr(message)?;
        if ty != Ty::Str {
            return unsupported("an exception whose message isn't a text", format!("{ty:?}"));
        }
        let text = self.hold(bare(code));
        let mut held = Vec::new();
        for (name, v) in props {
            let value = if v == message {
                text.clone()
            } else {
                let (code, ty) = self.expr(v)?;
                self.json_of(code, &ty)?
            };
            held.push(format!("{{Key: {}, Value: {value}}}", quote(name)));
        }
        let props = if held.is_empty() {
            String::new()
        } else {
            format!(", Props: php.Object{{{}}}", held.join(", "))
        };
        let names: Vec<String> = classes.iter().map(|c| quote(c)).collect();
        self.uses("app/php");
        let e = self.hold(format!(
            "&php.Exception{{Classes: []string{{{}}}, Message: {text}{props}}}",
            names.join(", ")
        ));
        Ok((e, Ty::Exc(classes.first().cloned().unwrap_or_default())))
    }

    /// `new X(..)` of a record: its properties in the constructor's order.
    fn new_record(&mut self, ty: &str, fields: &[(String, E)]) -> R<(String, Ty)> {
        let app = self.cx.app;
        let mut found = app
            .records
            .iter()
            .filter(|d| cognate_gen::body::app::record_type(&d.fqn) == ty);
        let Some(def) = found.next() else {
            return unsupported("a value class the IR doesn't list", ty.to_owned());
        };
        let def = record(app, &def.fqn)?;
        let mut values = Vec::new();
        for f in &def.fields {
            if fields.iter().filter(|(name, _)| *name == f.rust).count() != 1 {
                return unsupported("a value object without a property", f.php.clone());
            }
        }
        for (name, v) in fields {
            let Some(f) = def.fields.iter().find(|f| f.rust == *name) else {
                return unsupported("a property the IR doesn't list", name.clone());
            };
            let (code, from) = self.expr(v)?;
            let fits = from == f.ty
                || match &f.ty {
                    Ty::OptModel(m) => from == Ty::Null || from == Ty::Model(m.clone()),
                    Ty::Opt(inner) => from == Ty::Null || from == **inner,
                    _ => false,
                };
            if !fits {
                return unsupported(
                    "a value object's property of another type",
                    format!("${}: {from:?} for {:?}", f.php, f.ty),
                );
            }
            let code = if from == f.ty {
                bare(code)
            } else {
                self.converted(code, &from, &f.ty)
            };
            // Held where PHP evaluates the argument: a later one may run a query.
            let held = if code == "nil" { code } else { self.hold(code) };
            values.push(format!("{}: {held}", pascal(&f.rust)));
        }
        let ty = Ty::Record(def.fqn.clone());
        let go = self.typ(&ty)?;
        Ok((self.hold(format!("{go}{{{}}}", values.join(", "))), ty))
    }

    /// `app($class)` into an interface: the container builds the class the text names.
    fn class_dispatch(
        &mut self,
        class: &E,
        iface: &cognate_gen::php_ir::ClassRef,
        arms: &[(String, cognate_gen::body::app::DispatchArm)],
    ) -> R<(String, Ty)> {
        use cognate_gen::body::app::DispatchArm;
        let (code, ty) = self.expr(class)?;
        if ty != Ty::Str {
            return unsupported(
                "app($class) of a value that isn't a text",
                format!("{ty:?}"),
            );
        }
        let name = self.hold(bare(code));
        let mut classes = Vec::new();
        let mut makes = Vec::new();
        // A failed resolution has only the case-insensitive lookup key.
        let folded = arms.iter().any(|(_, a)| matches!(a, DispatchArm::Fail(..)));
        let name = if folded {
            self.uses("app/php");
            format!("php.StrToLower({name})")
        } else {
            name
        };
        for (key, arm) in arms {
            match arm {
                DispatchArm::Build(c) => {
                    classes.push(if folded { key.as_str() } else { c.fqn.as_str() });
                    makes.push(format!("return services.New{}(rt)", c.name));
                }
                DispatchArm::Fail(class, message) => {
                    classes.push(key.as_str());
                    makes.push(format!("phprt.Throw({}, {})", quote(class), quote(message)));
                }
            }
        }
        let ty = Ty::Obj(
            iface.fqn.clone(),
            cognate_gen::body::ObjTy::Service(iface.clone()),
        );
        let go = self.typ(&ty)?;
        self.uses("app/services");
        self.uses("app/phprt");
        let outer = "\t".repeat(self.depth);
        let mut call = format!("phprt.CatchIn(r, func(rt *phprt.Rt) {go} {{\n");
        for line in super::services::container_switch(&name, &classes, &makes) {
            let _ = writeln!(call, "{outer}\t{line}");
        }
        let _ = write!(call, "{outer}}})");
        Ok((self.fallible(call), ty))
    }

    /// A collection of models: its Go value, the model and whether it keeps PHP's keys.
    fn models_of(&mut self, list: &E, keyed: bool) -> R<(String, String, bool)> {
        let (code, ty) = self.expr(list)?;
        let m = match (ty, keyed) {
            (Ty::Models(m), false) | (Ty::KeyedModels(m), true) => m,
            (other, _) => {
                return unsupported(
                    "a collection method on a value that isn't a list of models",
                    format!("{other:?}"),
                );
            }
        };
        self.uses("app/php");
        self.uses("app/models");
        Ok((bare(code), m, keyed))
    }

    fn keyed_item(model: &str) -> String {
        format!("php.Keyed[models.{model}]")
    }

    /// A callback over a collection of models: `var` is the model, `key_var` its key; `body` gets
    /// the key's and the model's Go names.
    fn each_model(
        &mut self,
        (code, m, keyed): &(String, String, bool),
        var: &str,
        key_var: Option<&str>,
        body: impl FnOnce(&mut Self, &str, &str) -> R<()>,
    ) -> R<()> {
        if *keyed && key_var.is_some() {
            return unsupported(
                "a callback that reads the key of keyed models",
                var.to_owned(),
            );
        }
        let i = self.temp();
        let item = self.temp();
        let (head, key, model) = if *keyed {
            (
                format!("for _, {item} := range {code} {{"),
                format!("{item}.Key"),
                format!("{item}.Item"),
            )
        } else {
            (
                format!("for {i}, {item} := range {code} {{"),
                format!("int64({i})"),
                item.clone(),
            )
        };
        self.line(&head);
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        if !*keyed {
            self.line(&format!("_ = {i}"));
        }
        let v = local(var);
        self.line(&format!("{v} := {model}"));
        self.line(&format!("_ = {v}"));
        self.declare(var, Ty::Model(m.clone()));
        if let Some(k) = key_var {
            let kv = local(k);
            self.line(&format!("{kv} := {key}"));
            self.line(&format!("_ = {kv}"));
            self.declare(k, Ty::Int);
        }
        let result = body(self, &key, &model);
        self.pop_scope();
        self.depth -= 1;
        result?;
        self.line("}");
        Ok(())
    }

    /// A loop over a list of models for map()/flatMap(): `var` is the model, `key_var` its
    /// position; `push` adds the body's value (as an array value) to the result.
    fn models_loop(
        &mut self,
        list: &E,
        var: &str,
        key_var: Option<&str>,
        decl: &str,
        push: impl FnOnce(&mut Self, &str, &str),
        value: impl FnOnce(&mut Self) -> R<String>,
    ) -> R<()> {
        let (code, ty) = self.expr(list)?;
        let Ty::Models(m) = ty else {
            return unsupported(
                "map() of a value that isn't a list of models",
                format!("{ty:?}"),
            );
        };
        self.uses("app/php");
        self.line(decl);
        let i = self.temp();
        let item = self.temp();
        self.line(&format!("for {i}, {item} := range {} {{", bare(code)));
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        let result = (|| -> R<()> {
            self.line(&format!("_ = {i}"));
            let v = local(var);
            self.line(&format!("{v} := {item}"));
            self.line(&format!("_ = {v}"));
            self.declare(var, Ty::Model(m.clone()));
            if let Some(k) = key_var {
                let kv = local(k);
                self.line(&format!("{kv} := int64({i})"));
                self.line(&format!("_ = {kv}"));
                self.declare(k, Ty::Int);
            }
            let j = value(self)?;
            push(self, &i, &j);
            Ok(())
        })();
        self.pop_scope();
        self.depth -= 1;
        result?;
        self.line("}");
        Ok(())
    }

    /// The statements of a callback that gives a value (`CollOp::MapBlock`), in a closure its
    /// `return`s end; null when it ends without one (`falls_through`). The variable that holds
    /// the value.
    fn callback(&mut self, body: &[S], ret: &Ty, falls_through: bool) -> R<String> {
        let go = self.typ(ret)?;
        let zero = zero_for(ret, &go);
        let mut sub = self.sub(Mode::Function {
            zero: Some(zero.clone()),
        });
        let rendered = sub.stmts(body);
        sub.with_passed(rendered)?;
        if falls_through || !terminates(body) {
            sub.line(&format!("return {zero}, nil"));
        }
        if sub.tenant {
            return unsupported("a call that may start a tenant inside a callback", "");
        }
        let code = self.absorb(sub);
        let t = self.temp();
        self.line(&format!("{t}, err := func() ({go}, error) {{"));
        self.out.push_str(&code);
        self.line("}()");
        self.line("if err != nil {");
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        Ok(t)
    }

    /// JSON of a model the request created (Cognate's `AppE::Held`): the attributes PHP's model
    /// has, in its order, then the relations loaded on it.
    fn held(
        &mut self,
        of: &E,
        columns: &[String],
        left: &[String],
        when: Option<&E>,
    ) -> R<(String, Ty)> {
        let (code, flag) = match of {
            E::App(a) if when.is_none() => match &**a {
                AppE::Upsert(u) => {
                    let (m, made) = self.upsert(u)?;
                    (m, Some(made))
                }
                _ => (self.expr(of)?.0, None),
            },
            _ => (self.expr(of)?.0, None),
        };
        let flag = match (flag, when) {
            (None, Some(w)) => Some(self.expr(w)?.0),
            (f, _) => f,
        };
        self.uses("app/php");
        let list = |l: &[String]| {
            let l: Vec<String> = l.iter().map(|c| quote(c)).collect();
            format!("[]string{{{}}}", l.join(", "))
        };
        Ok((
            format!(
                "php.Held({}, {}, {}, {})",
                bare(code),
                flag.map_or_else(|| "true".to_owned(), bare),
                list(columns),
                list(left)
            ),
            Ty::Json,
        ))
    }

    /// `Model::create([...])`: the given columns and the timestamps written (Eloquent's insert:
    /// the columns it was given, `created_at` and `updated_at` at one time), the stored row read
    /// back (php.Create), with a JSON column's text as the `array` cast wrote it.
    fn create(
        &mut self,
        model: &str,
        fields: &[(String, E)],
        sent: &[(String, E)],
    ) -> R<(String, Ty)> {
        let m = self.model(model)?;
        let key = m.fields.iter().find(|f| f.name == "id" || f.key);
        if let Some(k) = key
            && !fields.iter().any(|(f, _)| *f == k.name)
            && !k.has_default
            && !matches!(k.ty, FieldType::I16 | FieldType::I32 | FieldType::I64)
        {
            return unsupported(
                "a create() whose key the model generates (HasUuids, HasUlids)",
                m.class.clone(),
            );
        }
        let mut values = Vec::new();
        let mut json = Vec::new();
        for (f, v) in fields {
            if sent.iter().any(|(x, _)| x == f) {
                continue;
            }
            let Some(field) = m.fields.iter().find(|x| &x.name == f) else {
                return unsupported("a model field the IR doesn't list", f.clone());
            };
            // The insert takes a bound value. A known float needs no nullable
            // model pointer, even when its column allows NULL.
            let (code, ty) = if let E::App(a) = v
                && let AppE::Column { value, col } = &**a
                && matches!(col.ty, FieldType::F32 | FieldType::F64)
                && col.nullable
                && !col.from_opt
            {
                let mut plain = col.clone();
                plain.nullable = false;
                self.column(value, &plain)?
            } else {
                self.field_value(m, f, v)?
            };
            if writes_array(&ty) {
                return unsupported(
                    "a create() of an array value (PHP's insert flattens it)",
                    format!("{f}: {ty:?}"),
                );
            }
            let bound = self.float_param(bare(code), &ty);
            let held = if bound == "nil" {
                bound
            } else {
                self.hold(bound)
            };
            values.push(format!("{}: {held}", quote(&model_column(m, f))));
            if field.ty == FieldType::Json {
                json.push((model_field(m, f), held));
            }
        }
        self.uses("app/php");
        self.uses("app/models");
        self.uses("go.laravel.com/db");
        let mut values = format!("db.Values{{{}}}", values.join(", "));
        if !sent.is_empty() {
            // A key the request left out isn't written: the column takes its default.
            values = self.hold(values);
            for (f, v) in fields {
                let Some((_, has)) = sent.iter().find(|(x, _)| x == f) else {
                    continue;
                };
                if m.fields
                    .iter()
                    .any(|x| &x.name == f && x.ty == FieldType::Json)
                {
                    return unsupported(
                        "a create() of a JSON column the request may leave out",
                        f.clone(),
                    );
                }
                let has = bare(self.expr(has)?.0);
                self.line(&format!("if {has} {{"));
                self.depth += 1;
                self.push_scope(BTreeMap::new());
                let bound = (|| -> R<String> {
                    let (code, ty) = self.field_value(m, f, v)?;
                    if writes_array(&ty) {
                        return unsupported(
                            "a create() of an array value (PHP's insert flattens it)",
                            format!("{f}: {ty:?}"),
                        );
                    }
                    Ok(self.float_param(bare(code), &ty))
                })();
                self.pop_scope();
                let bound = bound?;
                self.line(&format!(
                    "{values}[{}] = {bound}",
                    quote(&model_column(m, f))
                ));
                self.depth -= 1;
                self.line("}");
            }
        }
        // The IR gives every timestamp PHP stamps among the fields.
        let t = self.fallible(format!(
            "php.Create[models.{model}](r, {}, {values}, nil)",
            quote(&m.table)
        ));
        // A JSON column's text as PHP's model keeps it (the column may store it otherwise:
        // `jsonb` reorders the keys).
        for (field, held) in json {
            self.line(&format!("{t}.{field} = {held}"));
        }
        Ok((t, Ty::Model(model.to_owned())))
    }

    /// `$x?->field` on a model that may be null: nil when it is. A JSON column is its decoded
    /// value (nil for none: PHP's `??` and `=== null` don't tell the two apart).
    fn opt_field(&mut self, of: &E, field: &str) -> R<(String, Ty)> {
        let (code, ty) = self.expr(of)?;
        let Ty::OptModel(m) = &ty else {
            return unsupported("`?->` on a value that isn't a model", format!("{ty:?}"));
        };
        let m = self.model(m)?;
        let Some(f) = m.fields.iter().find(|x| x.name == field) else {
            return unsupported("a model field the IR doesn't list", field.to_owned());
        };
        let held = if is_plain_name(&code) {
            code
        } else {
            self.hold(bare(code))
        };
        if f.ty == FieldType::Json && !plain_json(f) {
            return unsupported(JSON_CAST_READ, json_cast_evidence(m, f));
        }
        let go_field = model_field(m, field);
        let t = self.temp();
        self.uses("app/php");
        if f.ty == FieldType::Json {
            self.line(&format!("var {t} any"));
            self.line(&format!("if {held} != nil {{"));
            self.depth += 1;
            if f.nullable {
                self.line(&format!("{t} = php.JSONColumnPtr({held}.{go_field})"));
            } else {
                self.line(&format!("{t} = php.JSONColumn({held}.{go_field})"));
            }
            self.depth -= 1;
            self.line("}");
            return Ok((t, Ty::Json));
        }
        let Some(inner) = column_ty(&f.ty) else {
            return unsupported("`?->` of a column of this type", format!("{:?}", f.ty));
        };
        let go = self.typ(&inner)?;
        self.line(&format!("var {t} *{go}"));
        self.line(&format!("if {held} != nil {{"));
        self.depth += 1;
        self.check_tiny(m, field, &held);
        if f.nullable {
            self.line(&format!("{t} = {held}.{go_field}"));
        } else {
            self.line(&format!("{t} = php.Ptr({held}.{go_field})"));
        }
        self.depth -= 1;
        self.line("}");
        Ok((t, Ty::Opt(Box::new(inner))))
    }

    /// `$x?->...` on a model that may be null (`AppE::OptChain`): nil when it is, else the body
    /// with the model as `cognate_of`, whose steps run only then, as PHP short-circuits the
    /// chain. `then` (`AppE::OptThen`): the body is nullable already and is the value as it is.
    /// A JSON value is nil for null, as `opt_field` holds it.
    fn opt_chain(&mut self, of: &E, body: &E, then: bool) -> R<(String, Ty)> {
        let (code, ty) = self.expr(of)?;
        let inner = match &ty {
            Ty::OptModel(m) => Ty::Model(m.clone()),
            // `$m->relation?->filter(..)` on a list of models that may be null.
            Ty::Opt(inner) if matches!(**inner, Ty::Models(_)) => (**inner).clone(),
            // The next call of such a chain: its value is a collection's array, so nil only when
            // the chain stopped at null.
            Ty::Json if is_collection_chain(of) => Ty::Json,
            _ => {
                return unsupported("`?->` on a value that isn't a model", format!("{ty:?}"));
            }
        };
        let held = if is_plain_name(&code) {
            code
        } else {
            self.hold(bare(code))
        };
        let t = self.temp();
        let decl_at = self.out.len();
        self.line(&format!("if {held} != nil {{"));
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        let alias = self.temp();
        let value = if inner == Ty::Json {
            held
        } else {
            deref(&held, &inner)
        };
        self.line(&format!("{alias} := {value}"));
        self.line(&format!("_ = {alias}"));
        self.narrow("cognate_of", inner, alias);
        let done = self.expr(body);
        self.pop_scope();
        let (bc, bt) = done?;
        let ty = match (&bt, then) {
            (Ty::Json, _) => Ty::Json,
            (Ty::Opt(_) | Ty::OptModel(_), true) => bt.clone(),
            (Ty::Model(m), false) => Ty::OptModel(m.clone()),
            (Ty::Opt(_) | Ty::OptModel(_) | Ty::Null, _) | (_, true) => {
                return unsupported(
                    "`?->` whose value is of this type",
                    format!("{bt:?} (then: {then})"),
                );
            }
            (other, false) => Ty::Opt(Box::new(other.clone())),
        };
        let value = self.converted(bc, &bt, &ty);
        self.line(&format!("{t} = {value}"));
        self.depth -= 1;
        self.line("}");
        let go = self.typ(&ty)?;
        let mut decl = "\t".repeat(self.depth);
        let _ = writeln!(decl, "var {t} {go}");
        self.out.insert_str(decl_at, &decl);
        Ok((t, ty))
    }

    /// A translated service's method (`E::Service`): the object (`new` or the providers'
    /// singleton), then the call, inside `phprt.Catch` (a PHP throwable the services raise is the
    /// handler's error).
    fn service(
        &mut self,
        class: &str,
        ctor: &str,
        method: &str,
        args: &[cognate_gen::body::ServiceArg],
        returns: &str,
    ) -> R<(String, Ty)> {
        use cognate_gen::body::ServiceArg;
        let mut a = Vec::new();
        for arg in args {
            match arg {
                ServiceArg::Value(v, kind) => {
                    let (code, _) = self.expr(v)?;
                    let code = bare(code);
                    a.push(match *kind {
                        "json" => {
                            self.uses("app/phprt");
                            format!("phprt.FromJSON({code})")
                        }
                        "str" | "int" | "float" | "bool" => code,
                        other => {
                            return unsupported("a service argument of this kind", other);
                        }
                    });
                }
                ServiceArg::Default(d) => {
                    let lit = super::services::default_lit(d);
                    if lit.starts_with("phprt.") {
                        self.uses("app/phprt");
                    }
                    if lit.starts_with("math.") {
                        self.uses("math");
                    }
                    a.push(lit);
                }
            }
        }
        let object = match ctor {
            "new" => format!("services.New{class}(rt)"),
            "cognate_booted" => format!("services.{class}_CognateBooted(rt)"),
            other => return unsupported("a service object made this way", other),
        };
        let (go, ty) = match returns {
            "json" => ("phprt.Value", Ty::Json),
            "str" => ("string", Ty::Str),
            "int" => ("int64", Ty::Int),
            "float" => ("float64", Ty::Float),
            "bool" => ("bool", Ty::Bool),
            other => {
                return unsupported("a service result of this kind", other);
            }
        };
        self.uses("app/services");
        self.uses("app/phprt");
        let outer = "\t".repeat(self.depth);
        let inner = "\t".repeat(self.depth + 1);
        let t = self.fallible(format!(
            "phprt.CatchIn(r, func(rt *phprt.Rt) {go} {{\n{inner}return {object}.{}({})\n{outer}}})",
            pascal(method),
            std::iter::once("rt".to_owned())
                .chain(a.iter().cloned())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        if ty == Ty::Json {
            return Ok((format!("phprt.ToJSON({t})"), Ty::Json));
        }
        Ok((t, ty))
    }

    /// An island's operands as Go statements inside its function literal (each shadows the
    /// handler's value it converts, as PHP's value), in Cognate's order (`cognate_i*` first).
    fn island_binds(&mut self, binds: &[cognate_gen::body::IslandBind]) -> R<String> {
        use cognate_gen::body::IslandConv;
        let ind = "\t".repeat(self.depth + 1);
        let mut out = String::new();
        let ordered = binds
            .iter()
            .filter(|b| b.name.starts_with("cognate_i"))
            .chain(binds.iter().filter(|b| !b.name.starts_with("cognate_i")));
        for b in ordered {
            let name = super::services::var(&b.name);
            let line = match b.conv {
                IslandConv::Null => format!("var {name} phprt.Value"),
                IslandConv::Copy | IslandConv::Str | IslandConv::OptStr => {
                    let (code, _) = self.expr(&b.value)?;
                    format!("{name} := {}", bare(code))
                }
                IslandConv::Json => {
                    let (code, _) = self.expr(&b.value)?;
                    format!("{name} := phprt.FromJSON({})", bare(code))
                }
                // An object, by reference: the island works on the handler's object.
                IslandConv::Obj | IslandConv::OptObj => {
                    let (code, _) = self.expr(&b.value)?;
                    format!("{name} := {}", bare(code))
                }
                IslandConv::Php => {
                    return unsupported(
                        "an island over a PHP value the handler holds",
                        b.name.clone(),
                    );
                }
            };
            let _ = writeln!(out, "{ind}{line}\n{ind}_ = {name}");
        }
        self.uses("app/phprt");
        Ok(out)
    }

    /// An island's value: PHP's expression over the operands, run inside `phprt.Catch`, then
    /// back as a body value.
    fn island_value(
        &mut self,
        binds: &[cognate_gen::body::IslandBind],
        value: &cognate_gen::php_ir::Expr,
        back: cognate_gen::body::IslandBack,
    ) -> R<(String, Ty)> {
        use cognate_gen::body::IslandBack;
        use cognate_gen::php_ir::Ty as PTy;
        let lines = self.island_binds(binds)?;
        let mut p = super::services::P::island(self.depth + 1);
        let code = p.expr(value).map_err(|why| Unsupported {
            construct: "an island the Laravel Go target can't print".to_owned(),
            evidence: why,
            services: false,
            also: Vec::new(),
        })?;
        let go = p.t(&value.ty).map_err(|why| Unsupported {
            construct: "an island of this type".to_owned(),
            evidence: why,
            services: false,
            also: Vec::new(),
        })?;
        self.imports.extend(std::mem::take(&mut p.imports));
        let ty = match (back, &value.ty) {
            (IslandBack::Json, _) => Ty::Json,
            (IslandBack::Str, _) => Ty::Str,
            (IslandBack::OptStr, _) => Ty::Opt(Box::new(Ty::Str)),
            (IslandBack::Copy, PTy::Int) => Ty::Int,
            (IslandBack::Copy, PTy::Float) => Ty::Float,
            (IslandBack::Copy, PTy::Bool) => Ty::Bool,
            (IslandBack::Copy, PTy::Opt(inner)) if **inner == PTy::Int => {
                Ty::Opt(Box::new(Ty::Int))
            }
            (IslandBack::Copy, PTy::Opt(inner)) if **inner == PTy::Float => {
                Ty::Opt(Box::new(Ty::Float))
            }
            (IslandBack::Copy, PTy::Opt(inner)) if **inner == PTy::Bool => {
                Ty::Opt(Box::new(Ty::Bool))
            }
            (IslandBack::Copy, PTy::Obj(c)) => {
                Ty::Obj(c.fqn.clone(), cognate_gen::body::ObjTy::Service(c.clone()))
            }
            // A nullable object (`?Shelf`): the services' pointer, interface or enum pointer, nil
            // for null (`go_type` gives the body the same Go type).
            (IslandBack::Copy, PTy::Opt(inner)) => match &**inner {
                PTy::Obj(c) => Ty::Opt(Box::new(Ty::Obj(
                    c.fqn.clone(),
                    cognate_gen::body::ObjTy::Service(c.clone()),
                ))),
                _ => {
                    return unsupported(
                        "an island's result of this type",
                        format!("{:?}", value.ty),
                    );
                }
            },
            (_, other) => {
                return unsupported("an island's result of this type", format!("{other:?}"));
            }
        };
        let outer = "\t".repeat(self.depth);
        let inner = "\t".repeat(self.depth + 1);
        let t = self.fallible(format!(
            "phprt.CatchIn(r, func(rt *phprt.Rt) {go} {{\n{lines}{inner}return {code}\n{outer}}})"
        ));
        if back == IslandBack::Json {
            return Ok((format!("phprt.ToJSON({t})"), Ty::Json));
        }
        Ok((t, ty))
    }

    /// An island's statements: PHP's statements over the operands inside `phprt.Catch`; the
    /// variables they write go back to the handler's.
    fn island_stmts(
        &mut self,
        binds: &[cognate_gen::body::IslandBind],
        muts: &[(String, cognate_gen::body::IslandBack)],
        block: &cognate_gen::php_ir::Block,
    ) -> R<()> {
        use cognate_gen::body::IslandBack;
        let lines = self.island_binds(binds)?;
        let mut p = super::services::P::island(self.depth + 1);
        let body = p.island_block(block).map_err(|why| Unsupported {
            construct: "an island the Laravel Go target can't print".to_owned(),
            evidence: why,
            services: false,
            also: Vec::new(),
        })?;
        self.imports.extend(std::mem::take(&mut p.imports));
        let outer = "\t".repeat(self.depth);
        let inner = "\t".repeat(self.depth + 1);
        if muts.is_empty() {
            self.line(&format!(
                "if err := phprt.RunIn(r, func(rt *phprt.Rt) {{\n{lines}{body}{outer}}}); err != nil {{"
            ));
            self.depth += 1;
            self.fail_line("err");
            self.depth -= 1;
            self.line("}");
            return Ok(());
        }
        let names: Vec<String> = muts.iter().map(|(n, _)| super::services::var(n)).collect();
        let t = self.fallible(format!(
            "phprt.CatchIn(r, func(rt *phprt.Rt) []phprt.Value {{\n{lines}{body}{inner}return []phprt.Value{{{}}}\n{outer}}})",
            names.join(", ")
        ));
        for (i, (n, back)) in muts.iter().enumerate() {
            let v = self.go_name(n);
            let Some(ty) = self.lookup(n).cloned() else {
                return unsupported(
                    "an island writing a variable the handler doesn't have",
                    n.clone(),
                );
            };
            let code = match back {
                IslandBack::Json => format!("phprt.ToJSON({t}[{i}])"),
                _ => {
                    let go = self.typ(&ty)?;
                    format!("{t}[{i}].({go})")
                }
            };
            self.line(&format!("{v} = {code}"));
        }
        Ok(())
    }

    /// The replacements of a translation, as an Object (nil for none).
    fn replace_object(&mut self, replace: &[(String, E)]) -> R<String> {
        if replace.is_empty() {
            return Ok("nil".to_owned());
        }
        let mut parts = Vec::new();
        for (k, v) in replace {
            let code = self.json_value(v)?;
            parts.push(format!("{{Key: {}, Value: {code}}}", quote(k)));
        }
        self.uses("app/php");
        Ok(format!("php.Object{{{}}}", parts.join(", ")))
    }

    /// A value inside a JSON array or object: anything PHP's json_encode reads (the runtime's
    /// encoder takes models, collections, dates and pointers as they are).
    fn json_value(&mut self, e: &E) -> R<String> {
        let (code, ty) = self.expr(e)?;
        self.tiny_json(&ty);
        if matches!(ty, Ty::Input(_)) {
            return Ok(format!("{code}.Array()"));
        }
        if truthy_is_not_nil(&ty) || matches!(ty, Ty::Obj(..)) {
            // json_encode() of an object reads its public properties (or JsonSerializable):
            // not what the encoder does with a Go struct.
            return unsupported("an object as a JSON value", format!("{ty:?}"));
        }
        Ok(bare(code))
    }

    // Reuse PHP's array operators, including key conversion, copy-on-write and thrown errors.
    fn array_operation(&mut self, expression: String) -> String {
        self.uses("app/phprt");
        let f = self.closure("func() any", &format!("return phprt.ToJSON({expression})"));
        self.fallible(format!("phprt.Catch({f})"))
    }

    fn binary(&mut self, op: BinOp, l: &E, r: &E, ty: &Ty) -> R<(String, Ty)> {
        let (lc, lt) = self.expr(l)?;
        if matches!(op, BinOp::And | BinOp::Or) {
            let lb = self.as_bool(lc, &lt);
            let mark = self.out.len();
            let (rc, rt) = self.expr(r)?;
            if self.out.len() == mark {
                let rb = self.as_bool(rc, &rt);
                let o = if op == BinOp::And { "&&" } else { "||" };
                return Ok((format!("({lb} {o} {rb})"), Ty::Bool));
            }
            // The right side runs steps of its own (a query, a call that may fail): they run
            // only when PHP evaluates it, as `&&` and `||` short-circuit.
            self.out.truncate(mark);
            let t = self.temp();
            self.line(&format!("{t} := {}", bare(lb)));
            let not = if op == BinOp::And { "" } else { "!" };
            self.line(&format!("if {not}{t} {{"));
            self.depth += 1;
            let (rc, rt) = self.expr(r)?;
            let rb = self.as_bool(rc, &rt);
            self.line(&format!("{t} = {}", bare(rb)));
            self.depth -= 1;
            self.line("}");
            return Ok((t, Ty::Bool));
        }
        let (rc, rt) = self.expr(r)?;
        let compare = |o: &str, strict: bool| -> R<(String, Ty)> {
            match (&lt, &rt) {
                (a, b) if a == b && matches!(a, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) => {
                    Ok((format!("({lc} {o} {rc})"), Ty::Bool))
                }
                (Ty::Int, Ty::Float) => Ok((format!("(float64({lc}) {o} {rc})"), Ty::Bool)),
                (Ty::Float, Ty::Int) => Ok((format!("({lc} {o} float64({rc}))"), Ty::Bool)),
                (Ty::Opt(_) | Ty::OptModel(_), Ty::Null)
                | (Ty::Null, Ty::Opt(_) | Ty::OptModel(_))
                    if o == "==" || o == "!=" =>
                {
                    Ok((format!("({lc} {o} {rc})"), Ty::Bool))
                }
                // `$x === 'a'` on a nullable value: null is never identical to a value.
                (Ty::Opt(x), y) | (y, Ty::Opt(x))
                    if **x == *y
                        && matches!(y, Ty::Str | Ty::Int | Ty::Float | Ty::Bool)
                        && strict
                        && (o == "==" || o == "!=") =>
                {
                    let (p, v) = if matches!(lt, Ty::Opt(_)) {
                        (&lc, &rc)
                    } else {
                        (&rc, &lc)
                    };
                    let not = if o == "!=" { "!" } else { "" };
                    Ok((
                        format!("{not}php.Is({}, {})", bare(p.clone()), bare(v.clone())),
                        Ty::Bool,
                    ))
                }
                // `$a === $b` on two nullable values: both null, or both the same value.
                (Ty::Opt(x), Ty::Opt(y))
                    if x == y
                        && matches!(**x, Ty::Str | Ty::Int | Ty::Float | Ty::Bool)
                        && strict
                        && (o == "==" || o == "!=") =>
                {
                    let not = if o == "!=" { "!" } else { "" };
                    Ok((
                        format!(
                            "{not}php.SameOpt({}, {})",
                            bare(lc.clone()),
                            bare(rc.clone())
                        ),
                        Ty::Bool,
                    ))
                }
                _ => unsupported("a comparison of these types", format!("{lt:?} {o} {rt:?}")),
            }
        };
        match op {
            BinOp::Identical => compare("==", true),
            BinOp::Eq => compare("==", false),
            BinOp::NotIdentical => compare("!=", true),
            BinOp::NotEq => compare("!=", false),
            BinOp::Lt => compare("<", false),
            BinOp::Le => compare("<=", false),
            BinOp::Gt => compare(">", false),
            BinOp::Ge => compare(">=", false),
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                let o = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    _ => "*",
                };
                let (code, result) = match (&lt, &rt) {
                    // Past the integers PHP goes on with a float: the request stops there (php.IntAdd).
                    (Ty::Int, Ty::Int) => {
                        self.uses("app/php");
                        let f = match op {
                            BinOp::Add => "IntAdd",
                            BinOp::Sub => "IntSub",
                            _ => "IntMul",
                        };
                        (
                            format!("php.{f}({}, {})", bare(lc.clone()), bare(rc.clone())),
                            Ty::Int,
                        )
                    }
                    (Ty::Float, Ty::Float) => (format!("{lc} {o} {rc}"), Ty::Float),
                    (Ty::Int, Ty::Float) => (format!("float64({lc}) {o} {rc}"), Ty::Float),
                    (Ty::Float, Ty::Int) => (format!("{lc} {o} float64({rc})"), Ty::Float),
                    _ => {
                        return unsupported(
                            "arithmetic on these types",
                            format!("{lt:?} {o} {rt:?} ({ty:?})"),
                        );
                    }
                };
                Ok((self.hold(code), result))
            }
            other => unsupported("this operator", format!("{other:?}")),
        }
    }

    fn as_bool(&mut self, code: String, ty: &Ty) -> String {
        match ty {
            Ty::Bool => code,
            Ty::OptModel(_) => format!("({code} != nil)"),
            t if truthy_is_not_nil(t) => format!("({code} != nil)"),
            _ => {
                self.uses("app/php");
                format!("php.Truthy({})", bare(code))
            }
        }
    }

    /// `c ? a : b`: a variable of the branches' type, set in an `if`, so a branch's lifted
    /// steps run only when PHP evaluates it.
    fn if_else(&mut self, c: &E, a: &E, b: &E) -> R<(String, Ty)> {
        let cond = self.condition(c)?;
        self.if_else_with(cond, None, a, b)
    }

    /// `if_else` on a Go condition; `narrow`: in the first branch the variable `name` is the
    /// value the pointer `ptr` holds (`match x { Some(x) => .., None => .. }`).
    fn if_else_with(
        &mut self,
        cond: String,
        narrow: Option<(String, Ty, String)>,
        a: &E,
        b: &E,
    ) -> R<(String, Ty)> {
        let t = self.temp();
        let decl_at = self.out.len();
        self.line(&format!("if {cond} {{"));
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        if let Some((name, inner, ptr)) = narrow {
            let alias = self.temp();
            self.line(&format!("{alias} := {}", deref(&ptr, &inner)));
            self.line(&format!("_ = {alias}"));
            self.narrow(&name, inner, alias);
        }
        // An empty model list takes the element type of the opposite arm.
        let branch = |g: &mut Self, e: &E| {
            if matches!(e, E::App(op) if matches!(&**op, AppE::Php { op: "empty_vec", .. })) {
                Ok(None)
            } else {
                g.expr(e).map(Some)
            }
        };
        let first = branch(self, a);
        self.pop_scope();
        // The branch's own assignment goes here once the type is known.
        let a_at = self.out.len();
        let a_depth = self.depth;
        self.depth -= 1;
        self.line("} else {");
        self.depth += 1;
        let ((ac, at), (bc, bt)) = match (first?, branch(self, b)?) {
            (Some(x), Some(y)) => (x, y),
            (Some(x @ (_, Ty::Models(_))), None) => {
                let empty = (format!("{}{{}}", self.typ(&x.1)?), x.1.clone());
                (x, empty)
            }
            (None, Some(y @ (_, Ty::Models(_)))) => {
                let empty = (format!("{}{{}}", self.typ(&y.1)?), y.1.clone());
                (empty, y)
            }
            _ => return unsupported("an empty model list without an element type", ""),
        };
        let ty = match (&at, &bt) {
            (x, Ty::Null) | (Ty::Null, x) => match x {
                Ty::Model(m) | Ty::OptModel(m) => Ty::OptModel(m.clone()),
                Ty::Opt(_) => x.clone(),
                Ty::Null => return unsupported("`?:` whose branches are both null", ""),
                other => Ty::Opt(Box::new(other.clone())),
            },
            (x, y) if x == y => x.clone(),
            (Ty::Model(m), Ty::OptModel(n)) | (Ty::OptModel(n), Ty::Model(m)) if m == n => {
                Ty::OptModel(m.clone())
            }
            (Ty::Opt(x), y) | (y, Ty::Opt(x)) if **x == *y => Ty::Opt(x.clone()),
            _ => {
                return unsupported(
                    "`?:` with branches of different types",
                    format!("{at:?} / {bt:?}"),
                );
            }
        };
        let b_code = self.converted(bc, &bt, &ty);
        self.line(&format!("{t} = {b_code}"));
        self.depth -= 1;
        self.line("}");
        let a_code = self.converted(ac, &at, &ty);
        let mut assign = "\t".repeat(a_depth);
        let _ = writeln!(assign, "{t} = {a_code}");
        self.out.insert_str(a_at, &assign);
        let go = self.typ(&ty)?;
        let mut decl = "\t".repeat(self.depth);
        let _ = writeln!(decl, "var {t} {go}");
        self.out.insert_str(decl_at, &decl);
        Ok((t, ty))
    }

    /// A branch's value as the type of the variable both branches set: null as nil, a value
    /// where a nullable one goes as a pointer to it.
    fn converted(&mut self, code: String, from: &Ty, to: &Ty) -> String {
        match (from, to) {
            (Ty::Null, _) => "nil".to_owned(),
            // An object of the services is nullable as it is.
            (x, Ty::Opt(_)) if is_handle(x) => bare(code),
            (Ty::Model(_), Ty::OptModel(_)) => {
                self.uses("app/php");
                format!("php.Ptr({})", bare(code))
            }
            (x, Ty::Opt(_)) if !matches!(x, Ty::Opt(_)) => {
                self.uses("app/php");
                format!("php.Ptr({})", bare(code))
            }
            _ => bare(code),
        }
    }

    /// The right side of `??` or `?:`: its code, its type and, when it does something PHP may
    /// not come to, the steps that make it, for the branch that needs it (one level deeper).
    fn right_side(&mut self, e: &E) -> R<(String, Ty, Option<String>)> {
        let ((code, ty), steps) = self.right_side_with(e, |g| g.expr(e))?;
        Ok((code, ty, steps))
    }

    fn right_side_with<X>(
        &mut self,
        e: &E,
        write: impl FnOnce(&mut Self) -> R<X>,
    ) -> R<(X, Option<String>)> {
        if lazy::settled(e) {
            return Ok((write(self)?, None));
        }
        let mark = self.out.len();
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        let made = write(self);
        self.pop_scope();
        self.depth -= 1;
        let made = made?;
        let steps = self.out.split_off(mark);
        let now = steps.is_empty() && lazy::unnoticed(e);
        Ok((made, (!now).then_some(steps)))
    }

    /// `$left ?? $right` whose right side runs `steps`.
    fn when_missing(
        &mut self,
        op: &str,
        left: String,
        lt: Ty,
        right: String,
        rt: Ty,
        steps: &str,
    ) -> R<(String, Ty)> {
        let fits = match (op, &lt, &rt) {
            ("json_or", Ty::Json, Ty::Json) => true,
            ("or_else", Ty::Opt(x), Ty::Opt(y)) => x == y,
            ("or_else", Ty::OptModel(x), Ty::OptModel(y)) => x == y,
            _ => false,
        };
        if !fits {
            return unsupported(
                format!("the PHP runtime operation `{op}` (AppE::Php)"),
                format!("{lt:?} ?? {rt:?}"),
            );
        }
        let t = self.temp();
        let go = self.typ(&lt)?;
        self.line(&format!("var {t} {go} = {}", bare(left)));
        self.line(&format!("if {t} == nil {{"));
        self.out.push_str(steps);
        self.line(&format!("\t{t} = {}", bare(right)));
        self.line("}");
        Ok((t, lt))
    }

    /// `$x ?? $default` on an optional value: the default is evaluated only when it is null.
    fn unwrap_or(&mut self, v: &E, d: &E) -> R<(String, Ty)> {
        let (vc, vt) = self.expr(v)?;
        if vt == Ty::Json {
            // A JSON value's `??`: the Go target holds a missing one as nil (`opt_field`).
            let (dc, steps) = self.right_side_with(d, |g| g.json_value(d))?;
            self.uses("app/php");
            if let Some(steps) = steps {
                return self.when_missing("json_or", vc, vt, dc, Ty::Json, &steps);
            }
            return Ok((format!("php.JSONOr({}, {})", bare(vc), bare(dc)), Ty::Json));
        }
        let inner = match &vt {
            Ty::OptModel(m) => Ty::Model(m.clone()),
            Ty::Opt(x) => (**x).clone(),
            other => {
                return unsupported("`??` on a value that isn't optional", format!("{other:?}"));
            }
        };
        let vc = if is_plain_name(&vc) {
            vc
        } else {
            let held = self.temp();
            self.line(&format!("{held} := {}", bare(vc)));
            held
        };
        let t = self.temp();
        let go = self.typ(&inner)?;
        self.line(&format!("var {t} {go}"));
        self.line(&format!("if {vc} != nil {{"));
        self.depth += 1;
        self.line(&format!("{t} = {}", deref(&vc, &inner)));
        self.depth -= 1;
        self.line("} else {");
        self.depth += 1;
        let (dc, dt) = self.expr(d)?;
        if dt != inner {
            return unsupported(
                "`??` with a default of another type",
                format!("{inner:?} / {dt:?}"),
            );
        }
        self.line(&format!("{t} = {}", bare(dc)));
        self.depth -= 1;
        self.line("}");
        Ok((t, inner))
    }

    fn func(&mut self, name: &str, args: &[E]) -> R<(String, Ty)> {
        let mut a = Vec::new();
        for x in args {
            a.push(self.expr(x)?);
        }
        let s = |i: usize| bare(a[i].0.clone());
        let ok =
            |want: &[Ty]| a.len() == want.len() && a.iter().zip(want).all(|((_, t), w)| t == w);
        let str1 = ok(&[Ty::Str]);
        let str2 = ok(&[Ty::Str, Ty::Str]);
        let result = match name {
            "trim" if str1 => (format!("php.Trim({})", s(0)), Ty::Str),
            "ltrim" if str1 => (format!("php.LTrim({})", s(0)), Ty::Str),
            "rtrim" if str1 => (format!("php.RTrim({})", s(0)), Ty::Str),
            "strtolower" if str1 => (format!("php.StrToLower({})", s(0)), Ty::Str),
            "strtoupper" if str1 => (format!("php.StrToUpper({})", s(0)), Ty::Str),
            "mb_strtolower" if str1 => (format!("php.MbStrToLower({})", s(0)), Ty::Str),
            "mb_strtoupper" if str1 => (format!("php.MbStrToUpper({})", s(0)), Ty::Str),
            "ucfirst" if str1 => (format!("php.UcFirst({})", s(0)), Ty::Str),
            "strlen" if str1 => (format!("php.StrLen({})", s(0)), Ty::Int),
            "php_truthy" if str1 => (format!("php.Truthy({})", s(0)), Ty::Bool),
            "str_contains" if str2 => {
                self.uses("strings");
                (format!("strings.Contains({}, {})", s(0), s(1)), Ty::Bool)
            }
            "str_starts_with" if str2 => {
                self.uses("strings");
                (format!("strings.HasPrefix({}, {})", s(0), s(1)), Ty::Bool)
            }
            "str_ends_with" if str2 => {
                self.uses("strings");
                (format!("strings.HasSuffix({}, {})", s(0), s(1)), Ty::Bool)
            }
            "max" if ok(&[Ty::Int, Ty::Int]) => (format!("max({}, {})", s(0), s(1)), Ty::Int),
            "min" if ok(&[Ty::Int, Ty::Int]) => (format!("min({}, {})", s(0), s(1)), Ty::Int),
            "max" if ok(&[Ty::Float, Ty::Float]) => (format!("max({}, {})", s(0), s(1)), Ty::Float),
            "min" if ok(&[Ty::Float, Ty::Float]) => (format!("min({}, {})", s(0), s(1)), Ty::Float),
            "mb_substr" if ok(&[Ty::Str, Ty::Int]) => {
                (format!("php.MbSubstr({}, {}, nil)", s(0), s(1)), Ty::Str)
            }
            "mb_substr" if ok(&[Ty::Str, Ty::Int, Ty::Null]) => {
                (format!("php.MbSubstr({}, {}, nil)", s(0), s(1)), Ty::Str)
            }
            "mb_substr" if ok(&[Ty::Str, Ty::Int, Ty::Int]) => (
                format!("php.MbSubstr({}, {}, php.Ptr({}))", s(0), s(1), s(2)),
                Ty::Str,
            ),
            // A route parameter's text in a named route's URL.
            "route_param" if ok(&[Ty::Str]) => (format!("php.RouteParam({})", s(0)), Ty::Str),
            _ => {
                return unsupported(
                    format!("{name}() with these argument types"),
                    format!("{:?}", a.iter().map(|x| &x.1).collect::<Vec<_>>()),
                );
            }
        };
        if result.0.starts_with("php.") {
            self.uses("app/php");
        }
        Ok(result)
    }

    /// Only the SQL parameter takes PHP's precision-14 text. The model and
    /// change checks keep the original float.
    fn float_param(&mut self, code: String, ty: &Ty) -> String {
        let writer = match ty {
            Ty::Float => "FloatParam",
            Ty::Opt(inner) if **inner == Ty::Float => "OptFloatParam",
            _ => return code,
        };
        self.uses("app/php");
        format!("php.{writer}({code})")
    }

    /// A value bound in a where() clause or a write. Times use the app zone's
    /// wall clock (Connection::prepareBindings), floats PHP's text.
    fn db_binding(&mut self, code: String, ty: &Ty) -> String {
        match ty {
            Ty::Time => {
                self.uses("app/php");
                format!("php.DBTime({code})")
            }
            Ty::Opt(inner) if **inner == Ty::Time => {
                self.uses("app/php");
                format!("php.OptDBTime({code})")
            }
            _ => self.float_param(code, ty),
        }
    }

    /// One where() clause of a query (`or`: an OR inside a group).
    fn clause(&mut self, m: &Model, f: &str, op: &str, v: &E, or: bool) -> R<String> {
        let col = model_column(m, f);
        let qcol = quote(&col);
        let (vc, vt) = if matches!(op, "is_null" | "is_not_null") {
            ("nil".to_owned(), Ty::Null)
        } else {
            self.expr(v)?
        };
        let op = match (op, &vt) {
            ("eq", Ty::Null) => "is_null",
            ("ne", Ty::Null) => "is_not_null",
            (other, _) => other,
        };
        Ok(match (op, or) {
            // A has-one or has-many relation's own constraint (`$parent->children()`,
            // Laravel 13 HasOneOrMany::addConstraints): `where(fk, '=', key)` and
            // `whereNotNull(fk)`, the key already converted to the column's type.
            ("eq_raw", false) => {
                format!(".Where({qcol}, \"=\", {}).WhereNotNull({qcol})", bare(vc))
            }
            // whereIn()/whereNotIn() of a list on a text column: each value as PHP binds it
            // (php.TextBindings); Laravel Go compiles an empty list as PHP's grammar does
            // (`0 = 1` / `1 = 1`, go.laravel.com db/query.go:620-623). Laravel Go has no
            // OrWhereIn: inside an OR group it is a group of its own.
            // ... and on an integer column: each value as PHP binds it there (php.IntBindings,
            // the column's size checked as the database checks it).
            (
                "is_in_text" | "is_not_in_text" | "is_in_i64" | "is_not_in_i64" | "is_in_i32"
                | "is_not_in_i32" | "is_in_i16" | "is_not_in_i16",
                _,
            ) => {
                if vt != Ty::Json {
                    return unsupported(
                        "whereIn() of a value that isn't a list",
                        format!("{vt:?}"),
                    );
                }
                self.uses("app/php");
                let call = if op.ends_with("_text") {
                    format!("php.TextBindings({})", bare(vc))
                } else {
                    format!("php.IntBindings(r, {}, {})", bare(vc), &op[op.len() - 2..])
                };
                let list = self.fallible(call);
                let method = if op.starts_with("is_in") {
                    "WhereIn"
                } else {
                    "WhereNotIn"
                };
                if or {
                    let either = self.query_closure(&m.name, &format!(".{method}({qcol}, {list})"));
                    format!(".OrWhereGroup({either})")
                } else {
                    format!(".{method}({qcol}, {list})")
                }
            }
            ("is_null", false) => format!(".WhereNull({qcol})"),
            ("is_not_null", false) => format!(".WhereNotNull({qcol})"),
            // Laravel Go has no OrWhereNull. A group of its own quotes the column as the driver
            // does: MySQL reads a name in double quotes as text, which is never null.
            ("is_null", true) => format!(
                ".OrWhereGroup({})",
                self.query_closure(&m.name, &format!(".WhereNull({qcol})"))
            ),
            ("is_not_null", true) => format!(
                ".OrWhereGroup({})",
                self.query_closure(&m.name, &format!(".WhereNotNull({qcol})"))
            ),
            ("is_in", false) => format!(".WhereIn({qcol}, {})", bare(vc)),
            ("is_not_in", false) => format!(".WhereNotIn({qcol}, {})", bare(vc)),
            // Laravel Go's own `like` lowers both sides or compares bytes on MySQL: PHP's leaves
            // it to the column's collation.
            ("like", _) if self.cx.app.driver == cognate_gen::ir::Driver::MySql => {
                let method = if or { "OrWhere" } else { "Where" };
                format!(".{method}({qcol}, \"like\", {})", bare(vc))
            }
            ("like", _) => {
                self.uses("app/php");
                let method = if or { "OrWhereLike" } else { "WhereLike" };
                format!(".{method}({qcol}, {}, php.LikeMatchesCase(r))", bare(vc))
            }
            (cmp, _) => {
                let sql = match cmp {
                    "eq" => "=",
                    "ne" => "!=",
                    "lt" => "<",
                    "le" => "<=",
                    "gt" => ">",
                    "ge" => ">=",
                    other => return unsupported("where() with this operator", other.to_owned()),
                };
                let method = if or { "OrWhere" } else { "Where" };
                let value = self.db_binding(bare(vc), &vt);
                format!(".{method}({qcol}, {}, {value})", quote(sql))
            }
        })
    }

    /// A query's conditions and order, as calls on its builder.
    fn builder_clauses(&mut self, m: &Model, q: &AppQuery) -> R<String> {
        let model = &q.model;
        let mut b = String::new();
        for (f, op, v) in &q.filters {
            let c = self.clause(m, f, op, v, false)?;
            b.push_str(&c);
        }
        for group in &q.groups {
            let mut inner = String::new();
            for (i, (f, op, v)) in group.iter().enumerate() {
                let c = self.clause(m, f, op, v, i > 0)?;
                inner.push_str(&c);
            }
            if group.is_empty() {
                continue;
            }
            let _ = write!(b, ".WhereGroup({})", self.query_closure(model, &inner));
        }
        for (f, desc) in &q.order {
            let col = quote(&model_column(m, f));
            if *desc {
                let _ = write!(b, ".OrderByDesc({col})");
            } else {
                let _ = write!(b, ".OrderBy({col})");
            }
        }
        Ok(b)
    }

    /// A clause of `when()`: the query so far in a variable, and the clause added to it, its values
    /// worked out only when the test holds.
    fn conditional(&mut self, m: &Model, query: String, when: &When) -> R<String> {
        self.uses("go.laravel.com/model");
        self.uses("app/models");
        let q = self.hold(query);
        let test = self.condition(&when.test)?;
        self.line(&format!("if {test} {{"));
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        let added = self.conditional_clause(m, &q, when);
        self.pop_scope();
        let guards = added?;
        for _ in 0..=guards {
            self.depth -= 1;
            self.line("}");
        }
        Ok(q)
    }

    /// The statements in the `if`; how many more it opened.
    fn conditional_clause(&mut self, m: &Model, q: &str, when: &When) -> R<usize> {
        for (binding, value, ty) in &when.guards {
            let (code, vt) = self.expr(value)?;
            if is_handle(ty) || vt != Ty::Opt(Box::new(ty.clone())) {
                return unsupported(
                    "an optional value of another type compared in a query",
                    format!("{vt:?} for {ty:?}"),
                );
            }
            let held = self.hold(bare(code));
            self.line(&format!("if {held} != nil {{"));
            self.depth += 1;
            self.narrow(binding, ty.clone(), format!("*{held}"));
        }
        let model = &m.name;
        let clause = match when.any.as_slice() {
            [(f, op, v)] => self.clause(m, f, op, v, false)?,
            any => {
                let mut inner = String::new();
                for (i, (f, op, v)) in any.iter().enumerate() {
                    inner.push_str(&self.clause(m, f, op, v, i > 0)?);
                }
                format!(".WhereGroup({})", self.query_closure(model, &inner))
            }
        };
        self.line(&format!("{q} = {q}{clause}"));
        Ok(when.guards.len())
    }

    /// A query of the app-level rules (`AppE::Query`): its clauses, groups, order, limit, row
    /// lock and eager loads, and what it returns.
    fn app_query(&mut self, q: &AppQuery) -> R<(String, Ty)> {
        if let Some(c) = &q.connection {
            // The app's default database (cognate-gen's `config::sets_up`), which is the central one:
            // stancl/tenancy's CentralConnection, config('tenancy.database.central_connection').
            let central_key = c == "config:tenancy.database.central_connection";
            // The model's own connection is the app's default one: inside a tenant it is the
            // central database (php.OnCentral).
            let mut central = q.clone();
            central.connection = None;
            return self.central(
                &E::App(Box::new(AppE::Query(Box::new(central)))),
                central_key.then_some(CENTRAL_KEY),
            );
        }
        if let QEnd::MySqlUpsert(write) = &q.end {
            self.uses("go.laravel.com/db");
            let mut values = Vec::new();
            for (id, text) in &write.rows {
                let mut row = format!("\"id\": int64({id})");
                for (key, value) in text {
                    let _ = write!(row, ", {}: {}", quote(key), quote(value));
                }
                values.push(format!("{{{row}}}"));
            }
            let rows = self.fallible(format!(
                "db.Table({}).Upsert(r, []db.Values{{{}}}, []string{{\"id\"}}, []string{{{}}})",
                quote(&write.table),
                values.join(", "),
                quote(&write.update)
            ));
            return Ok((rows, Ty::Int));
        }
        if !q.guards.is_empty() {
            return self.guarded_query(q);
        }
        let m = self.model(&q.model)?;
        let class = m.class.clone();
        let model = q.model.clone();
        let mut b = format!("model.Query[models.{model}]()");
        b.push_str(&self.builder_clauses(m, q)?);
        for when in &q.whens {
            b = self.conditional(m, b, when)?;
        }
        if let Some(n) = q.limit {
            let _ = write!(b, ".Limit({n})");
        }
        if let Some(lock) = q.lock {
            if lock.contains("shared") {
                b.push_str(".SharedLock()");
            } else if lock.contains("for_update") {
                b.push_str(".LockForUpdate()");
            } else {
                return unsupported("this row lock", lock.to_owned());
            }
            if lock.contains("skip_locked") {
                b.push_str(".SkipLocked()");
            }
            if lock.contains("no_wait") {
                b.push_str(".NoWait()");
            }
        }
        // Eager loads, nested ones (`items.product`) too: each segment a relation of the model
        // before it that Laravel Go loads (its field's name, the relation's name there).
        let mut with = Vec::new();
        let mut paths: Vec<Vec<(String, String)>> = Vec::new();
        for w in &q.with {
            let mut cur = m;
            let mut steps = Vec::new();
            for seg in w.split('.') {
                let Some(x) = cur
                    .relations
                    .iter()
                    .find(|x| x.php_name == seg || x.field == seg)
                    .filter(|x| super::models::loadable(x))
                else {
                    return unsupported(
                        "with() of a relation of this kind",
                        format!("{}::{w}", m.class),
                    );
                };
                steps.push((x.field.clone(), golang::pascal(&x.field)));
                cur = self.model(&x.target)?;
                self.tiny_json(&Ty::Model(x.target.clone()));
            }
            let names: Vec<&str> = steps.iter().map(|(f, _)| f.as_str()).collect();
            with.push(quote(&names.join(".")));
            paths.push(steps);
        }
        if !with.is_empty() {
            let soft = q.soft_with.as_deref().unwrap_or_default();
            let plain: Vec<String> = with
                .iter()
                .filter(|w| !soft.iter().any(|(p, _)| quote(p) == **w))
                .cloned()
                .collect();
            if !plain.is_empty() {
                let _ = write!(b, ".With({})", plain.join(", "));
            }
            for (path, target) in soft {
                self.model(target)?;
                let kept = self.query_closure(target, ".WhereNull(\"deleted_at\")");
                let _ = write!(b, ".WithWhere({}, {kept})", quote(path));
            }
        }
        if q.end.gives_models() {
            for (field, soft) in &q.counts {
                if !super::models::counted(m).any(|r| r.field == *field) {
                    return unsupported(
                        "withCount() of a relation of this kind",
                        format!("{}::{field}", m.class),
                    );
                }
                let _ = match soft {
                    Some(target) => write!(
                        b,
                        ".WithCountWhere({}, {})",
                        quote(field),
                        self.query_closure(target, ".WhereNull(\"deleted_at\")")
                    ),
                    None => write!(b, ".WithCount({})", quote(field)),
                };
            }
        }
        self.uses("go.laravel.com/model");
        self.uses("app/models");
        let marks = with.join(", ");
        Ok(match &q.end {
            QEnd::Get | QEnd::Page(..) => {
                self.uses("app/php");
                let b = match &q.end {
                    QEnd::Page(state, _) => {
                        let (state, _) = self.expr(state)?;
                        format!("{b}.Offset(php.PageOffset({state})).Limit(php.PageLimit({state}))")
                    }
                    _ => b,
                };
                let t = self.fallible(format!("php.Get(r, {b})"));
                if let QEnd::Page(state, true) = &q.end {
                    let (state, _) = self.expr(state)?;
                    self.line(&format!("{state}, {t} = php.SimplePage({state}, {t})"));
                }
                if !with.is_empty() {
                    self.uses("app/php");
                    for l in mark_lines(&t, "rows", &marks, &paths) {
                        self.line(&l);
                    }
                }
                (t, Ty::Models(model))
            }
            QEnd::First => {
                self.uses("app/php");
                let t = self.fallible(format!("php.First(r, {b})"));
                if !with.is_empty() {
                    for l in mark_lines(&t, "ptr", &marks, &paths) {
                        self.line(&l);
                    }
                }
                (t, Ty::OptModel(model))
            }
            QEnd::FirstOrFail => {
                self.uses("app/php");
                let t = self.fallible(format!("php.FirstOrFail(r, {b}, {})", quote(&class)));
                if !with.is_empty() {
                    for l in mark_lines(&t, "val", &marks, &paths) {
                        self.line(&l);
                    }
                }
                (t, Ty::Model(model))
            }
            QEnd::Find(key, fail) => {
                // `findOrFail($key)`: the key as the app gave it, held once; the query takes it in
                // its column's form, `ModelNotFoundException` prints it as given.
                let given = match &q.find_key {
                    Some((x, _)) => {
                        let (code, ty) = self.expr(x)?;
                        let held = self.hold(bare(code));
                        self.narrow(FIND_KEY, ty, held.clone());
                        Some(held)
                    }
                    None => None,
                };
                let (k, ty) = self.expr(key)?;
                let k = self.float_param(k, &ty);
                self.uses("app/php");
                // Laravel Go's `Find` parses a text key itself, so a key the database reads is a
                // clause of the query.
                let read =
                    matches!(key, E::App(a) if matches!(&**a, AppE::Php { op: "int_key", .. }));
                let b = if read {
                    format!(
                        "{b}.Where({}, \"=\", {})",
                        quote(&model_column(m, "id")),
                        bare(k.clone())
                    )
                } else {
                    b
                };
                if *fail {
                    let k = bare(k);
                    let given = given.unwrap_or_else(|| k.clone());
                    let t = self.fallible(if read {
                        format!(
                            "php.QueryFirstOrMissing(r, {b}, {given}, {})",
                            quote(&class)
                        )
                    } else {
                        format!(
                            "php.QueryFindOrFail(r, {b}, {k}, {given}, {})",
                            quote(&class)
                        )
                    });
                    if !with.is_empty() {
                        for l in mark_lines(&t, "val", &marks, &paths) {
                            self.line(&l);
                        }
                    }
                    (t, Ty::Model(model))
                } else {
                    let t = self.fallible(if read {
                        format!("php.First(r, {b})")
                    } else {
                        format!("php.QueryFind(r, {b}, {})", bare(k))
                    });
                    if !with.is_empty() {
                        for l in mark_lines(&t, "ptr", &marks, &paths) {
                            self.line(&l);
                        }
                    }
                    (t, Ty::OptModel(model))
                }
            }
            QEnd::Count => {
                self.uses("app/php");
                (self.fallible(format!("php.Count(r, {b})")), Ty::Int)
            }
            QEnd::Exists => (self.fallible(format!("{b}.Exists(r)")), Ty::Bool),
            // The type of a `date` column shows it as PHP does.
            QEnd::Pluck(col) | QEnd::PluckCast(col, "date") => {
                let _ = self.tiny_slot(m, col);
                let Some(f) = m.fields.iter().find(|f| &f.name == col) else {
                    return unsupported("pluck() of a column the model doesn't have", col.clone());
                };
                if f.ty == FieldType::Json && !plain_json(f) {
                    return unsupported(JSON_CAST_READ, json_cast_evidence(m, f));
                }
                let read = plucked(self.cx.app, f)?;
                let col = quote(&model_column(m, col));
                self.uses("app/php");
                let call = match read {
                    Some((read, time)) => {
                        if time {
                            self.uses("time");
                        }
                        format!("php.PluckAs(r, {b}, {col}, {read})")
                    }
                    None => format!("php.Pluck(r, {b}, {col})"),
                };
                (self.fallible(call), Ty::Json)
            }
            // A `hashed` column holds the hash's text, which is what PHP plucks.
            QEnd::PluckCast(col, op) => {
                let _ = self.tiny_slot(m, col);
                let col = quote(&model_column(m, col));
                self.uses("app/php");
                let f = if *op == "decrypt" {
                    "php.DecryptPluck"
                } else {
                    "php.Pluck"
                };
                (self.fallible(format!("{f}(r, {b}, {col})")), Ty::Json)
            }
            QEnd::GetFields(fields, alone) => {
                let rows = if *alone {
                    let columns: Vec<String> = fields.iter().map(|(_, c, _)| quote(c)).collect();
                    self.fallible(format!("php.GetColumns(r, {b}, {})", columns.join(", ")))
                } else {
                    self.fallible(format!("php.Get(r, {b})"))
                };
                self.uses("app/php");
                let t = self.temp();
                let mut parts = Vec::new();
                for (f, column, _) in fields {
                    let Some(x) = m.fields.iter().find(|x| &x.name == f) else {
                        return unsupported("get() of a column the model doesn't have", f.clone());
                    };
                    if x.ty == FieldType::Json && !plain_json(x) {
                        return unsupported(JSON_CAST_SHOWN, json_cast_evidence(m, x));
                    }
                    let field = model_field(m, f);
                    let value = match self.tiny_slot(m, f) {
                        Some(slot) => format!("row.{slot}.JSON(row.{field})"),
                        None => super::models::shown(self.cx.app, x, format!("row.{field}")),
                    };
                    parts.push(format!("{{Key: {}, Value: {value}}}", quote(column)));
                }
                self.line(&format!("{t} := make([]any, 0, len({rows}))"));
                self.line(&format!("for _, row := range {rows} {{"));
                self.depth += 1;
                self.line(&format!(
                    "{t} = append({t}, php.Object{{{}}})",
                    parts.join(", ")
                ));
                self.depth -= 1;
                self.line("}");
                (t, Ty::Json)
            }
            QEnd::Delete => {
                let rows = self.fallible(format!("{b}.Delete(r)"));
                (rows, Ty::Int)
            }
            QEnd::Update(sets) => {
                self.uses("go.laravel.com/db");
                let mut values = Vec::new();
                for (f, v) in sets {
                    let (code, ty) = self.field_value(m, f, v)?;
                    if writes_array(&ty) {
                        return unsupported(
                            "an update() of an array value (PHP's insert flattens it)",
                            format!("{f}: {ty:?}"),
                        );
                    }
                    let code = bare(code);
                    let held = if code == "nil" {
                        // Go gives `nil` no type of its own.
                        code
                    } else {
                        self.hold(code)
                    };
                    let bound = self.float_param(held, &ty);
                    values.push(format!("{}: {bound}", quote(&model_column(m, f))));
                }
                // Laravel Go stamps the rows itself where the values don't.
                if self.rows_to_update(m, &values).starts_with("db.") {
                    return unsupported(
                        "a query's update() of a model PHP doesn't stamp",
                        m.class.clone(),
                    );
                }
                let rows =
                    self.fallible(format!("{b}.Update(r, db.Values{{{}}})", values.join(", ")));
                (rows, Ty::Int)
            }
            other => {
                return unsupported(
                    "a query that ends this way",
                    format!("QEnd::{}", describe_dbg(other)),
                );
            }
        })
    }

    /// A query whose filters compare optional values with NOT NULL columns (Cognate's
    /// `AppQuery::guards`). PHP's `where($col, null)` matches no row there, so the query runs
    /// only when every value is there, each bound unwrapped to its name. Otherwise the result is
    /// what the query would give without a row: no rows (an empty list), null, 0, false, `[]`;
    /// for firstOrFail()/findOrFail() Eloquent's ModelNotFoundException, as the query's own
    /// no-row path (php.FirstOrFail, php.QueryFindOrFail) throws it: keyless for firstOrFail()
    /// and findOrFail(null), with the key as the app gave it otherwise. findOrFail()'s key is
    /// bound first (`FIND_KEY`), as the Rust target binds it: a guard can be that key itself.
    fn guarded_query(&mut self, q: &AppQuery) -> R<(String, Ty)> {
        let mut inner = q.clone();
        inner.guards.clear();
        // findOrFail($key): the key as the app gave it, held once.
        let mut given = None;
        if let Some((x, xt)) = &q.find_key {
            let (code, ty) = self.expr(x)?;
            if &ty != xt {
                return unsupported(
                    "findOrFail() with a key of another type than Cognate gave it",
                    format!("{ty:?} for {xt:?}"),
                );
            }
            let gk = self.hold(bare(code));
            self.narrow(FIND_KEY, ty.clone(), gk.clone());
            given = Some((gk, ty));
        }
        let mut held = Vec::new();
        for (binding, value, ty) in &q.guards {
            let (code, vt) = self.expr(value)?;
            if is_handle(ty) || vt != Ty::Opt(Box::new(ty.clone())) {
                return unsupported(
                    "an optional value of another type compared in a query",
                    format!("{vt:?} for {ty:?}"),
                );
            }
            let h = self.hold(bare(code));
            held.push((binding.clone(), h, ty.clone()));
        }
        // The key itself optional: a guard holds it, so it is there in the query's branch.
        if let Some((_, Ty::Opt(_))) = &given {
            let guarded = q
                .guards
                .iter()
                .any(|(_, v, _)| matches!(v, E::Var(name, _) if name == FIND_KEY));
            if !guarded {
                return unsupported(
                    "findOrFail() of an optional key without its guard",
                    q.model.clone(),
                );
            }
        }
        // The query, rendered inside the branch where every value is there.
        let outer_out = std::mem::take(&mut self.out);
        self.depth += 1;
        self.push_scope(BTreeMap::new());
        for (binding, h, ty) in &held {
            let v = self.temp();
            self.line(&format!("{v} := *{h}"));
            self.line(&format!("_ = {v}"));
            self.narrow(binding, ty.clone(), v);
        }
        if let Some((gk, ty)) = &given {
            // The query takes the key bound above, unwrapped where it was optional.
            let ty = match ty {
                Ty::Opt(t) => {
                    let v = self.temp();
                    self.line(&format!("{v} := *{gk}"));
                    self.line(&format!("_ = {v}"));
                    self.narrow(FIND_KEY, (**t).clone(), v);
                    (**t).clone()
                }
                t => t.clone(),
            };
            inner.find_key = Some((E::Var(FIND_KEY.to_owned(), ty.clone()), ty));
        }
        let res = self.app_query(&inner);
        self.pop_scope();
        let body = std::mem::replace(&mut self.out, outer_out);
        self.depth -= 1;
        let (code, ty) = res?;
        let go = self.typ(&ty)?;
        let t = self.temp();
        let cond: Vec<String> = held.iter().map(|(_, h, _)| format!("{h} != nil")).collect();
        self.line(&format!("var {t} {go}"));
        self.line(&format!("if {} {{", cond.join(" && ")));
        self.out.push_str(&body);
        self.depth += 1;
        self.line(&format!("{t} = {}", bare(code)));
        self.depth -= 1;
        let class = self.model(&q.model)?.class.clone();
        match &q.end {
            QEnd::FirstOrFail | QEnd::Find(_, true) => {
                self.line("} else {");
                self.depth += 1;
                let key = match (&q.end, &given) {
                    (QEnd::FirstOrFail, _) => "nil".to_owned(),
                    // findOrFail(null) is keyless: an optional key goes as nil when it is null.
                    (_, Some((gk, Ty::Opt(_)))) => {
                        let k = self.temp();
                        self.line(&format!("var {k} any"));
                        self.line(&format!("if {gk} != nil {{"));
                        self.depth += 1;
                        self.line(&format!("{k} = *{gk}"));
                        self.depth -= 1;
                        self.line("}");
                        k
                    }
                    (_, Some((gk, _))) => gk.clone(),
                    (_, None) => {
                        return unsupported(
                            "findOrFail() without its key as given",
                            q.model.clone(),
                        );
                    }
                };
                self.uses("app/php");
                self.fail_line(&format!("php.ModelNotFound({}, {key})", quote(&class)));
                self.depth -= 1;
            }
            // A JSON list: PHP's empty array; no rows: an empty list, not a nil one.
            QEnd::Pluck(_)
            | QEnd::PluckCast(..)
            | QEnd::GetFields(..)
            | QEnd::Get
            | QEnd::Page(..) => {
                let empty = if matches!(q.end, QEnd::Get | QEnd::Page(..)) {
                    format!("{go}{{}}")
                } else {
                    "[]any{}".to_owned()
                };
                self.line("} else {");
                self.depth += 1;
                self.line(&format!("{t} = {empty}"));
                self.depth -= 1;
            }
            // The zero value is the empty one: nil, 0, false.
            _ => {}
        }
        self.line("}");
        Ok((t, ty))
    }

    fn query(
        &mut self,
        model: &str,
        filters: &[(String, &'static str, E)],
        order: &[(String, bool)],
        limit: Option<i64>,
        terminal: &QueryEnd,
    ) -> R<(String, Ty)> {
        let m = self.model(model)?;
        let class = m.class.clone();
        let mut q = format!("model.Query[models.{model}]()");
        for (f, op, v) in filters {
            let col = quote(&model_column(m, f));
            let (vc, vt) = self.expr(v)?;
            if vt == Ty::Null {
                match *op {
                    "eq" => {
                        let _ = write!(q, ".WhereNull({col})");
                        continue;
                    }
                    "ne" => {
                        let _ = write!(q, ".WhereNotNull({col})");
                        continue;
                    }
                    _ => return unsupported("a comparison with null in where()", (*op).to_owned()),
                }
            }
            let sql = match *op {
                "eq" => "=",
                "ne" => "!=",
                "lt" => "<",
                "le" => "<=",
                "gt" => ">",
                "ge" => ">=",
                other => return unsupported("where() with this operator", other.to_owned()),
            };
            let value = self.db_binding(bare(vc), &vt);
            let _ = write!(q, ".Where({col}, {}, {value})", quote(sql));
        }
        for (f, desc) in order {
            let col = quote(&model_column(m, f));
            if *desc {
                let _ = write!(q, ".OrderByDesc({col})");
            } else {
                let _ = write!(q, ".OrderBy({col})");
            }
        }
        if let Some(n) = limit {
            let _ = write!(q, ".Limit({n})");
        }
        self.uses("go.laravel.com/model");
        self.uses("app/models");
        Ok(match terminal {
            QueryEnd::Get => {
                self.uses("app/php");
                let t = self.fallible(format!("php.Get(r, {q})"));
                (t, Ty::Models(model.to_owned()))
            }
            QueryEnd::GetFields(fields) => {
                let rows = self.fallible(format!("php.Get(r, {q})"));
                self.uses("app/php");
                let t = self.temp();
                let mut parts = Vec::new();
                for (f, column) in fields {
                    let Some(x) = m.fields.iter().find(|x| &x.name == f) else {
                        return unsupported("get() of a column the model doesn't have", f.clone());
                    };
                    if x.ty == FieldType::Json && !plain_json(x) {
                        return unsupported(JSON_CAST_SHOWN, json_cast_evidence(m, x));
                    }
                    let field = model_field(m, f);
                    let value = match self.tiny_slot(m, f) {
                        Some(slot) => format!("row.{slot}.JSON(row.{field})"),
                        None => super::models::shown(self.cx.app, x, format!("row.{field}")),
                    };
                    parts.push(format!("{{Key: {}, Value: {value}}}", quote(column)));
                }
                self.line(&format!("{t} := make([]any, 0, len({rows}))"));
                self.line(&format!("for _, row := range {rows} {{"));
                self.depth += 1;
                self.line(&format!(
                    "{t} = append({t}, php.Object{{{}}})",
                    parts.join(", ")
                ));
                self.depth -= 1;
                self.line("}");
                (t, Ty::Json)
            }
            QueryEnd::First => {
                self.uses("app/php");
                let t = self.fallible(format!("php.First(r, {q})"));
                (t, Ty::OptModel(model.to_owned()))
            }
            QueryEnd::FirstOrFail => {
                self.uses("app/php");
                let t = self.fallible(format!("php.FirstOrFail(r, {q}, {})", quote(&class)));
                (t, Ty::Model(model.to_owned()))
            }
            QueryEnd::Count => {
                self.uses("app/php");
                let t = self.fallible(format!("php.Count(r, {q})"));
                (t, Ty::Int)
            }
            QueryEnd::Exists => {
                let t = self.fallible(format!("{q}.Exists(r)"));
                (t, Ty::Bool)
            }
        })
    }

    /// What a redirect leaves in the session.
    fn flash(&mut self, flash: &Flash) -> R<String> {
        Ok(match flash {
            Flash::With { key, value } => {
                let v = self.json_value(value)?;
                format!("php.FlashWith({}, {v})", quote(key))
            }
            Flash::Errors(fields) => {
                self.uses("go.laravel.com/validation");
                let mut parts = Vec::new();
                for (key, messages) in fields {
                    let mut list = Vec::new();
                    for m in messages {
                        list.push(bare(self.text(m)?));
                    }
                    parts.push(format!(
                        "validation.FieldError{{Field: {}, Messages: []string{{{}}}}}",
                        quote(key),
                        list.join(", ")
                    ));
                }
                format!("php.FlashErrors({})", parts.join(", "))
            }
            Flash::Input(only) => {
                self.reads_input = true;
                let keys: Vec<String> = only.iter().flatten().map(|k| quote(k)).collect();
                format!("php.FlashInput({})", keys.join(", "))
            }
        })
    }

    /// The model methods a view calls, added to `list` (`php.ViewCalls`): each a closure the
    /// render runs when it reaches the call, as PHP does.
    fn view_calls(&mut self, list: &str, calls: &[cognate_gen::body::views::ViewCallE]) -> R<()> {
        for call in calls {
            let mut sub = self.sub(Mode::Function {
                zero: Some("nil".to_owned()),
            });
            let value = sub.json_value(&call.value)?;
            sub.line(&format!("return {value}, nil"));
            if sub.tenant {
                // The rest of the view would render in the tenant, as PHP's does.
                return unsupported(
                    "a call that may start a tenant inside a view",
                    call.files.first().cloned().unwrap_or_default(),
                );
            }
            self.tmp = sub.tmp;
            self.imports.extend(std::mem::take(&mut sub.imports));
            self.adapters.append(&mut sub.adapters);
            if self.tiny.is_none() {
                self.tiny = sub.tiny.take();
            }
            self.reads_input |= sub.reads_input;
            self.uses("app/php");
            self.line(&format!("{list}.Add({}, func() (any, error) {{", call.n));
            self.out.push_str(&sub.out);
            let files: Vec<String> = call.files.iter().map(|f| quote(f)).collect();
            self.line(&format!("}}, {})", files.join(", ")));
        }
        Ok(())
    }

    /// The response a body returns: PHP's response objects, and Laravel's conversion of
    /// anything else (text as HTML, arrays and models as JSON).
    fn response(&mut self, e: &E) -> R<String> {
        // A response another method gives is passed on as it is, with nothing of php/: Go builds no
        // file with an import it doesn't use. `response_of` imports it for the rest.
        if !matches!(e, E::App(_) | E::Var(..)) {
            self.uses("app/php");
        }
        Ok(match e {
            E::JsonResponse {
                value,
                status,
                content,
            } => {
                let v = self.json_value(value)?;
                let f = if *content { "Content" } else { "JSONResponse" };
                format!("php.{f}({v}, {status})")
            }
            E::Text { value, status } => {
                let v = self.text(value)?;
                format!("php.HTMLResponse({}, {status})", bare(v))
            }
            E::Redirect { to, status, flash } => {
                let response = match &**to {
                    E::Func(name, args) if name == "redirect_away" && args.len() == 1 => {
                        let v = self.text(&args[0])?;
                        format!("php.RedirectAway({}, {status})", bare(v))
                    }
                    E::Func(name, _) if name == cognate_gen::body::redirect::BACK => {
                        format!("php.RedirectBack(r, {status})")
                    }
                    E::Func(name, args)
                        if name == cognate_gen::body::redirect::INTENDED && args.len() == 1 =>
                    {
                        let v = self.text(&args[0])?;
                        format!("php.RedirectIntended(r, {}, {status})", bare(v))
                    }
                    other => {
                        let v = self.text(other)?;
                        format!("php.Redirect(r, {}, {status})", bare(v))
                    }
                };
                if flash.is_empty() {
                    response
                } else {
                    let flash: R<Vec<String>> = flash.iter().map(|f| self.flash(f)).collect();
                    format!("php.Flashed(r, {response}, {})", flash?.join(", "))
                }
            }
            E::NoContent => "php.NoContent()".to_owned(),
            E::View {
                name, data, calls, ..
            } => {
                if !self.cx.views.contains(name) {
                    return unsupported("a view the target didn't convert", name.clone());
                }
                let mut parts = Vec::new();
                for (k, v) in data {
                    let code = self.json_value(v)?;
                    parts.push(format!("{{Key: {}, Value: {code}}}", quote(k)));
                }
                if calls.is_empty() {
                    return Ok(format!(
                        "php.View(r, {}, php.Object{{{}}})",
                        quote(name),
                        parts.join(", ")
                    ));
                }
                let list = self.temp();
                self.line(&format!("var {list} php.ViewCalls"));
                self.view_calls(&list, calls)?;
                format!(
                    "php.ViewWithCalls(r, {}, php.Object{{{}}}, {list})",
                    quote(name),
                    parts.join(", ")
                )
            }
            // `view($name, [..])` with a name computed at run time (Cognate's ViewComputed): one of
            // the views it can name, rendered as a view of that name; one this target or Cognate
            // didn't convert answers 501; any other name is FileViewFinder's
            // InvalidArgumentException (php.ViewNotFound), after the data, as PHP evaluates
            // view()'s arguments before it finds the view.
            E::ViewComputed {
                name,
                views,
                untranslated,
                namespaces,
                data,
                calls,
                ..
            } => {
                let (code, ty) = self.expr(name)?;
                if ty != Ty::Str {
                    return unsupported("a view name that isn't text", format!("{ty:?}"));
                }
                let v = self.hold(bare(code));
                let (known, unknown): (Vec<&String>, Vec<&String>) =
                    views.iter().partition(|n| self.cx.views.contains(*n));
                if known.is_empty() {
                    return unsupported(
                        "a view whose name is computed, among views the target didn't convert",
                        describe_e(e),
                    );
                }
                let mut parts = Vec::new();
                for (k, x) in data {
                    let c = self.json_value(x)?;
                    parts.push(format!("{{Key: {}, Value: {c}}}", quote(k)));
                }
                let names =
                    |list: &[&String]| list.iter().map(|n| quote(n)).collect::<Vec<_>>().join(", ");
                // Each view that calls model methods has its own list of them (a list without any
                // is a view with `@vite`, which this target renders as any other).
                let calls: Vec<_> = calls
                    .iter()
                    .filter(|(view, list)| !list.is_empty() && known.contains(&view))
                    .collect();
                let list = (!calls.is_empty()).then(|| self.temp());
                if let Some(list) = &list {
                    self.line(&format!("var {list} php.ViewCalls"));
                }
                self.line(&format!("switch {v} {{"));
                let plain: Vec<&String> = known
                    .iter()
                    .copied()
                    .filter(|n| !calls.iter().any(|(view, _)| view == *n))
                    .collect();
                if !plain.is_empty() {
                    self.line(&format!("case {}:", names(&plain[..])));
                }
                for (view, of) in calls {
                    self.line(&format!("case {}:", quote(view)));
                    self.depth += 1;
                    self.view_calls(list.as_deref().unwrap_or_default(), of)?;
                    self.depth -= 1;
                }
                let mut not_here: Vec<&String> = unknown;
                not_here.extend(untranslated.iter());
                if !not_here.is_empty() {
                    self.line(&format!("case {}:", names(&not_here[..])));
                    self.depth += 1;
                    self.fail_line(&format!(
                        "php.NotTranslatedHere(\"a view the target didn't convert: \" + {v})"
                    ));
                    self.depth -= 1;
                }
                self.line("default:");
                self.depth += 1;
                let known_ns: Vec<String> = namespaces.iter().map(|n| quote(n)).collect();
                let ns = if known_ns.is_empty() {
                    String::new()
                } else {
                    format!(", {}", known_ns.join(", "))
                };
                self.fail_line(&format!("php.ViewNotFound({v}{ns})"));
                self.depth -= 1;
                self.line("}");
                let data = parts.join(", ");
                match list {
                    Some(list) => {
                        format!("php.ViewWithCalls(r, {v}, php.Object{{{data}}}, {list})")
                    }
                    None => format!("php.View(r, {v}, php.Object{{{data}}})"),
                }
            }
            other => {
                let (code, ty) = self.expr(other)?;
                return self.response_of(code, ty);
            }
        })
    }

    /// Laravel's response of a value a body returns.
    fn response_of(&mut self, code: String, ty: Ty) -> R<String> {
        self.tiny_json(&ty);
        if ty == Ty::Response {
            return Ok(code);
        }
        self.uses("app/php");
        Ok(match ty {
            Ty::Str => format!("php.HTMLResponse({}, 200)", bare(code)),
            Ty::Int | Ty::Float | Ty::Bool => {
                format!("php.HTMLResponse(php.Str({}), 200)", bare(code))
            }
            Ty::Null => "php.HTMLResponse(\"\", 200)".to_owned(),
            Ty::Json => format!("php.Content({}, 200)", bare(code)),
            Ty::Model(_) | Ty::Models(_) => {
                format!("php.JSONResponse({}, 200)", bare(code))
            }
            other => {
                return unsupported("returning a value of this type", format!("{other:?}"));
            }
        })
    }
}

/// The date format letters `php.CarbonFormat` (php/carbon.go) writes.
const CARBON_FORMAT_LETTERS: &str = "djmnYyHGhgisAauvUPO";

/// Code without the parentheses around the whole of it.
fn bare(s: String) -> String {
    if s.starts_with('(') && s.ends_with(')') {
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escaped = false;
        for (i, c) in s.char_indices() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_str = false;
                }
                continue;
            }
            match c {
                '"' => in_str = true,
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 && i + 1 < s.len() {
                return s;
            }
        }
        return s[1..s.len() - 1].to_owned();
    }
    s
}

fn is_plain_name(code: &str) -> bool {
    !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `x := code` would give the variable another Go type than the body's (an untyped
/// constant).
fn typed_literal_needed(ty: &Ty) -> bool {
    // An array value is `any`: a literal (`[]any{..}`, `php.Object{..}`) or a constant would
    // give the variable a narrower Go type than a later assignment (an island's result).
    matches!(ty, Ty::Json)
}

/// Eloquent's change check of a float (`Cmp::Float`, `Cmp::FloatText`).
fn float_check(cmp: Cmp, nullable: bool, held: &str, attribute: &str) -> String {
    let f = if cmp == Cmp::Float {
        "FloatChanged"
    } else {
        "FloatTextChanged"
    };
    if nullable {
        format!("php.{f}({held}, {attribute})")
    } else {
        format!("php.{f}(php.Ptr({held}), php.Ptr({attribute}))")
    }
}

/// Whether a written value (`held`, as it is written) differs from the model's attribute, as
/// Eloquent's `isDirty()` compares them.
fn change_check(
    field: &cognate_gen::ir::Field,
    ty: &Ty,
    cmp: Cmp,
    held: &str,
    attribute: &str,
) -> R<String> {
    let nullable = field.nullable;
    let json = field.ty == FieldType::Json;
    let plain = matches!(ty, Ty::Str | Ty::Int | Ty::Float | Ty::Bool);
    let opt =
        matches!(ty, Ty::Opt(inner) if matches!(**inner, Ty::Str | Ty::Int | Ty::Float | Ty::Bool));
    Ok(match cmp {
        Cmp::Eq | Cmp::Bool if plain && !nullable => format!("{held} != {attribute}"),
        Cmp::Eq | Cmp::Bool if opt && nullable => format!("!php.SameOpt({held}, {attribute})"),
        Cmp::Float | Cmp::FloatText
            if if nullable {
                *ty == Ty::Opt(Box::new(Ty::Float))
            } else {
                *ty == Ty::Float
            } =>
        {
            float_check(cmp, nullable, held, attribute)
        }
        Cmp::Json if json && *ty == Ty::Str && !nullable => {
            format!("php.JSONChanged({held}, {attribute})")
        }
        Cmp::JsonOpt if json && *ty == Ty::Opt(Box::new(Ty::Str)) && nullable => {
            format!("php.JSONChangedPtr({held}, {attribute})")
        }
        // A date attribute: the value is held as it is written (php.DBTime), the model's
        // attribute as Eloquent reads it.
        Cmp::Time if *ty == Ty::Time && !nullable => {
            format!("php.HeldTimeChanged({held}, {attribute})")
        }
        Cmp::TimeOpt if nullable && matches!(ty, Ty::Opt(inner) if **inner == Ty::Time) => {
            format!("php.OptHeldTimeChanged({held}, {attribute})")
        }
        _ => {
            return unsupported(
                "an update() value whose change check isn't generated",
                format!("{}: {ty:?} ({cmp:?})", field.name),
            );
        }
    })
}

/// A value PHP writes as an array: Eloquent's insert flattens it (Query\Builder::insert,
/// Arr::flatten) and PostgreSQL's update grammar json_encodes it (Laravel 13.45
/// Query/Grammars/PostgresGrammar.php:690-696); neither is generated.
fn writes_array(ty: &Ty) -> bool {
    match ty {
        Ty::Json => true,
        Ty::Opt(inner) => writes_array(inner),
        _ => false,
    }
}

/// A time, or one that may be null (a nullable timestamp column's value).
fn is_time(ty: &Ty) -> bool {
    match ty {
        Ty::Time => true,
        Ty::Opt(inner) => **inner == Ty::Time,
        _ => false,
    }
}

/// Cognate's runtime gaps (a path of a translated body that answers 501) the Go target renders as
/// its own runtime 501: text written to a date column in a form only strtotime() reads
/// (php.DateFromText) and a tenant ended inside it (bridgeapp.EndTenant). Any other one keeps
/// the whole body a gap.
fn runtime_gaps_rendered(gaps: &[Gap]) -> bool {
    gaps.iter().all(|g| {
        g.construct == "text written to a date column in a form only strtotime() reads"
            || g.construct == "tenancy()->end() inside a tenant"
            || g.construct
                == "text for a time column without a date cast in a form the time table doesn't prove"
            // What sends a job asks `php.QueueReady` before its first statement (`queue_ready`).
            || g.construct == PUSHED_INSIDE
            || g.construct.starts_with("job on the queue driver `")
            || g.construct.starts_with("job on a ")
    })
}

/// The analysis's gap of a job PHP pushes before the commit of the transaction it is sent in, where the
/// jobs' connection isn't read.
const PUSHED_INSIDE: &str = "job pushed to a queue inside a transaction";

/// How a dispatch names what sends its job (`AppS::Dispatch`).
struct JobSend<'s> {
    after_commit: Option<bool>,
    connection: Option<&'s str>,
    queue: Option<&'s str>,
    site: &'s str,
}

/// The job a dispatch's path (`crate::jobs::X`) names.
fn job_name(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// The jobs `body` may run in its own request, on the `sync` driver: those it sends, and those
/// they send.
pub(super) fn jobs_of(app: &App, body: &[S]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut bodies = vec![body];
    while let Some(body) = bodies.pop() {
        for s in cognate_gen::queue_sites::sent(app, body) {
            if !names.insert(s.job.clone()) {
                continue;
            }
            for j in app.jobs.iter().filter(|j| j.name == s.job) {
                bodies.extend(j.body.as_deref());
                bodies.extend(j.failed.as_ref().map(|(_, b)| b.as_slice()));
            }
        }
    }
    names
}

/// The line a handler or a middleware that may send a job starts with (`php.QueueReady`): what
/// this app can't send answers 501 there, before a row is written. `gaps`: the body's run-time
/// gaps, which name the dispatches inside a transaction (`None`: not known, so each may be).
fn queue_ready(cx: &Ctx, body: &[S], gaps: Option<&[Gap]>) -> String {
    let sites = cognate_gen::queue_sites::queue_sites(cx.app, body, gaps);
    if sites.is_empty() {
        return String::new();
    }
    let list = queue_list(&sites, "php.");
    format!(
        "\tif err := php.QueueReady(r, {list}); err != nil {{\n\t\treturn web.Fail(err)\n\t}}\n"
    )
}

/// The same sites in a handler (php.QueueSite) or the route check (in package php).
pub(super) fn queue_list(sites: &[cognate_gen::queue_sites::QueueSite], prefix: &str) -> String {
    fn one(s: &cognate_gen::queue_sites::QueueSite, prefix: &str) -> String {
        let mut fields = vec![format!("At: {}", quote(&s.at))];
        if let Some(c) = &s.connection {
            fields.push(format!("Connection: {prefix}Ptr({})", quote(c)));
        }
        if let Some(b) = s.after_commit {
            fields.push(format!("AfterCommit: {prefix}Ptr({b})"));
        }
        if s.inside {
            fields.push("Inside: true".to_owned());
        }
        if !s.then.is_empty() {
            let then = s
                .then
                .iter()
                .map(|site| one(site, prefix))
                .collect::<Vec<_>>()
                .join(", ");
            fields.push(format!("Then: []{prefix}QueueSite{{{then}}}"));
        }
        format!("{{{}}}", fields.join(", "))
    }
    sites
        .iter()
        .map(|site| format!("{prefix}QueueSite{}", one(site, prefix)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The Go type of a rendered job.
pub(super) fn job_type(name: &str) -> String {
    format!("Job{}", pascal(name))
}

/// The Go names of a job's properties, beside its methods'.
fn job_fields(j: &Job) -> Vec<(&str, &Ty, String)> {
    let mut taken: BTreeSet<String> = [
        "Run",
        "Fail",
        "Handle",
        "Failed",
        "JobName",
        "JobOptions",
        "SentIn",
        JOB_TENANT,
    ]
    .map(str::to_owned)
    .into();
    j.fields
        .iter()
        .map(|(name, ty)| {
            let go = golang::unique(pascal(name), &mut taken);
            (name.as_str(), ty, go)
        })
        .collect()
}

/// The field of the tenant a job was sent in (stancl's `QueueTenancyBootstrapper`).
const JOB_TENANT: &str = "CognateTenant";

/// Whether the app's jobs carry the tenant they were sent in: PHP's do, and this app starts tenants.
/// Without the bootstrapper PHP's worker runs every job outside a tenant.
fn job_tenant(app: &App, j: &Job) -> bool {
    j.tenant.is_some() && super::laravel_go::tenancy(app)
}

/// The variable that holds a job's model property, read again.
fn job_model_var(go: &str) -> String {
    format!("cognate_goJob{go}")
}

/// A model property's key: its Go field, its Go type and its column.
fn job_model_key(m: &Model) -> R<(String, &'static str, String)> {
    let Some(key) = m.fields.iter().find(|f| f.name == "id" || f.key) else {
        return unsupported("a queued job with a model without a key", m.class.clone());
    };
    let go = match key.ty {
        FieldType::I16 | FieldType::I32 | FieldType::I64 => "int64",
        FieldType::Text | FieldType::Uuid => "string",
        _ => {
            return unsupported(
                "a queued job with a model whose key isn't text or an integer",
                m.class.clone(),
            );
        }
    };
    Ok((model_field(m, &key.name), go, model_column(m, &key.name)))
}

/// A queued job (`ir::App.jobs`) as Go: a struct of its properties, with PHP's `handle()` and
/// `failed()` as `Run` and `Fail`, and the methods Laravel Go's queue calls. `stops`: the gap of a
/// body that reaches a method the target doesn't render.
pub(super) fn job(
    cx: &Ctx,
    j: &Job,
    stops: &dyn Fn(&[S]) -> Option<Gap>,
) -> Result<Rendered, Unsupported> {
    let Some(body) = &j.body else {
        return unsupported(
            "a queued job Cognate doesn't translate",
            j.gaps
                .first()
                .map(|g| format!("{}: {} {}", j.php_class, g.construct, g.evidence))
                .unwrap_or_else(|| j.php_class.clone()),
        );
    };
    if !runtime_gaps_rendered(&j.runtime_gaps) {
        return unsupported(
            "a queued job that fails closed on some paths (runtime gaps)",
            j.php_class.clone(),
        );
    }
    for body in [Some(body), j.failed.as_ref().map(|(_, b)| b)]
        .into_iter()
        .flatten()
    {
        if let Some(g) = stops(body) {
            return unsupported(g.construct, g.evidence);
        }
    }
    if j.tries.is_some_and(|n| n < 1) {
        return unsupported("a queued job without a limit of tries", j.php_class.clone());
    }
    let name = job_type(&j.name);
    let fields = job_fields(j);
    let mut imports: BTreeSet<String> = ["context", "go.laravel.com/web", "app/php"]
        .map(str::to_owned)
        .into();
    let mut rows = Vec::new();
    for (field, ty, go) in &fields {
        rows.push(vec![go.clone(), job_field_type(cx, j, field, ty)?]);
    }
    let tenant = job_tenant(cx.app, j);
    if tenant {
        imports.insert("app/bridgeapp".to_owned());
        rows.push(vec![
            JOB_TENANT.to_owned(),
            "*string".to_owned(),
            "`json:\"tenant_id\"`".to_owned(),
        ]);
    }
    let run = job_method(cx, j, &fields, body, None)?;
    let (var, failed) = match &j.failed {
        Some((var, stmts)) => (Some(var.as_str()), stmts.as_slice()),
        None => (None, &[] as &[S]),
    };
    let fail = job_method(cx, j, &fields, failed, Some(var))?;
    let mut options = Vec::new();
    if let Some(n) = j.tries {
        options.push(format!("Tries: {n}"));
    }
    if !j.backoff.is_empty() {
        let list: Vec<String> = j
            .backoff
            .iter()
            .map(|s| format!("{s} * time.Second"))
            .collect();
        options.push(format!("Backoff: []time.Duration{{{}}}", list.join(", ")));
    }
    if let Some(s) = j.timeout {
        options.push(format!("Timeout: {s} * time.Second"));
    }
    if let Some(n) = j.max_exceptions {
        options.push(format!("MaxErrors: {n}"));
    }
    let doc = format!(
        "{name} is PHP's queued job `{}` ({}): its data as the queue keeps it.\n",
        j.php_class, j.source
    );
    let mut code = golang::comment(&doc, "");
    if rows.is_empty() {
        let _ = writeln!(code, "type {name} struct{{}}");
    } else {
        let _ = write!(
            code,
            "type {name} struct {{\n{}}}\n",
            golang::align(&rows, "\t")
        );
    }
    let _ = write!(
        code,
        "\n// JobName is the PHP class.\nfunc ({name}) JobName() string {{ return {} }}\n",
        quote(&j.php_class)
    );
    if !options.is_empty() {
        imports.insert("go.laravel.com/queue".to_owned());
        if !j.backoff.is_empty() || j.timeout.is_some() {
            imports.insert("time".to_owned());
        }
        let _ = write!(
            code,
            "\n// JobOptions are the class's settings for a worker.\nfunc ({name}) JobOptions() queue.Options {{\n\treturn queue.Options{{{}}}\n}}\n",
            options.join(", ")
        );
    }
    let _ = write!(
        code,
        "\n// Handle is a worker's attempt.\nfunc (cognate_goJob {name}) Handle(ctx context.Context) error {{\n\treturn php.WorkJob(ctx, cognate_goJob)\n}}\n\n// Failed is a worker giving the job up.\nfunc (cognate_goJob {name}) Failed(ctx context.Context, err error) error {{\n\treturn php.FailJob(ctx, cognate_goJob, err)\n}}\n"
    );
    // stancl starts the job's tenant before PHP reads the job's data, and ends it after `failed()`.
    let (run_name, fail_name) = if tenant {
        let _ = write!(
            code,
            "\n// Run is `handle()` in the tenant the job was sent in, outside one for a job sent outside.\nfunc (cognate_goJob {name}) Run(r *web.Request, cognate_goAttempt int64) error {{\n\treturn bridgeapp.RunJob(r, cognate_goJob.{JOB_TENANT}, func(r *web.Request) error {{ return cognate_goJob.run(r, cognate_goAttempt) }})\n}}\n\n// Fail is `failed()`, there too.\nfunc (cognate_goJob {name}) Fail(r *web.Request, cognate_goError *php.Exception) error {{\n\treturn bridgeapp.RunJob(r, cognate_goJob.{JOB_TENANT}, func(r *web.Request) error {{ return cognate_goJob.fail(r, cognate_goError) }})\n}}\n\n// SentIn is the job as sent in another tenant, or outside one.\nfunc (cognate_goJob {name}) SentIn(tenant *string) php.Job {{\n\tcognate_goJob.{JOB_TENANT} = tenant\n\n\treturn cognate_goJob\n}}\n"
        );
        ("run", "fail")
    } else {
        ("Run", "Fail")
    };
    let _ = write!(
        code,
        "\n// {run_name} is `handle()`.\nfunc (cognate_goJob {name}) {run_name}(r *web.Request, cognate_goAttempt int64) error {{\n{}}}\n",
        run.code
    );
    let _ = write!(
        code,
        "\n// {fail_name} is `failed()`{}.\nfunc (cognate_goJob {name}) {fail_name}(r *web.Request, {} *php.Exception) error {{\n{}}}\n",
        if j.failed.is_some() {
            ""
        } else {
            ", which the class hasn't got"
        },
        var.map_or_else(|| "_".to_owned(), local),
        fail.code
    );
    imports.extend(run.imports);
    imports.extend(fail.imports);
    if !run.adapters.is_empty() || !fail.adapters.is_empty() {
        return unsupported("a queued job that calls a PHP adapter", j.php_class.clone());
    }
    Ok(Rendered {
        code,
        imports,
        tiny: run.tiny.or(fail.tiny),
        adapters: Vec::new(),
        failed: Vec::new(),
    })
}

/// The Go type a job's property is kept as.
fn job_field_type(cx: &Ctx, j: &Job, field: &str, ty: &Ty) -> R<String> {
    let evidence = format!("{}::${field}", j.php_class);
    Ok(match ty {
        Ty::Int | Ty::Str | Ty::Bool | Ty::Float => go_type(ty)?,
        Ty::Opt(inner) if matches!(**inner, Ty::Int | Ty::Str | Ty::Bool | Ty::Float) => {
            go_type(ty)?
        }
        Ty::Json => "php.JobArray".to_owned(),
        Ty::Model(name) => {
            let Some(m) = cx.app.models.iter().find(|m| m.name == *name) else {
                return unsupported("a queued job with a model the IR doesn't list", evidence);
            };
            if !j.serializes_models {
                return unsupported(
                    "a queued job that keeps a whole model (no `SerializesModels`)",
                    evidence,
                );
            }
            // PHP loads again what was loaded below a relation, too; the model lists its own only.
            let deep = m.relations.iter().any(|r| {
                r.kind == RelationKind::MorphTo
                    || cx
                        .app
                        .models
                        .iter()
                        .any(|t| t.name == r.target && !t.relations.is_empty())
            });
            if deep {
                return unsupported(
                    "a queued job with a model whose relations have relations of their own",
                    evidence,
                );
            }
            format!("php.JobModel[{}]", job_model_key(m)?.1)
        }
        _ => return unsupported("a queued job's property of this type", evidence),
    })
}

/// `handle()` (`hook`: `failed()`, with its parameter's name when the class has it): the model
/// properties read again, then the body.
fn job_method(
    cx: &Ctx,
    j: &Job,
    fields: &[(&str, &Ty, String)],
    body: &[S],
    hook: Option<Option<&str>>,
) -> Result<Rendered, Unsupported> {
    let mut g = Gen::new(cx);
    g.mode = Mode::Function { zero: None };
    g.job = Some(j);
    if let Some(Some(var)) = hook {
        g.declare(var, Ty::Exc("Throwable".to_owned()));
    }
    for (_, ty, go) in fields {
        if let Ty::Model(name) = ty {
            g.job_model(name, go)?;
        }
    }
    // The analysis ends each body with a return, one that ends in a `throw` too.
    let body = match body.split_last() {
        Some((S::ReturnUnit, rest)) if terminates(rest) => rest,
        _ => body,
    };
    g.all_gaps = cx.all_gaps;
    let rendered = g.stmts(body);
    g.all_gaps = false;
    g.with_passed(rendered)?;
    if g.tenant {
        return unsupported("a queued job that starts a tenant", j.php_class.clone());
    }
    if g.session {
        return unsupported("a queued job that writes the session", j.php_class.clone());
    }
    if g.reads_input {
        return unsupported(
            "a queued job that reads the request's input",
            j.php_class.clone(),
        );
    }
    if !terminates(body) {
        g.line("return nil");
    }
    Ok(Rendered {
        code: g.out,
        imports: g.imports,
        tiny: g.tiny,
        adapters: g.adapters,
        failed: Vec::new(),
    })
}

impl Gen<'_, '_> {
    /// A job's model property read again (`SerializesModels::restoreModel()`): by its key, on the
    /// write connection, soft-deleted rows too, then the relations it had loaded.
    fn job_model(&mut self, name: &str, go: &str) -> R<()> {
        let m = self.model(name)?;
        let (_, _, column) = job_model_key(m)?;
        for path in [
            "go.laravel.com/db",
            "go.laravel.com/model",
            "app/models",
            "app/php",
        ] {
            self.uses(path);
        }
        let v = job_model_var(go);
        let gone = |g: &mut Self| {
            g.line("if cognate_goErr != nil {");
            g.line("\treturn php.JobModelError(cognate_goErr)");
            g.line("}");
        };
        self.line(&format!(
            "{v}, cognate_goErr := php.FirstOrFail(db.Writer(r), model.Query[models.{name}]().Where({}, \"=\", cognate_goJob.{go}.Key), {})",
            quote(&column),
            quote(&m.class)
        ));
        gone(self);
        if super::models::loaded_relations_method(m).is_some() {
            self.line(&format!("if len(cognate_goJob.{go}.Relations) != 0 {{"));
            self.depth += 1;
            self.line(&format!(
                "{v}, cognate_goErr = php.Load(r, {v}, cognate_goJob.{go}.Relations...)"
            ));
            gone(self);
            self.depth -= 1;
            self.line("}");
        }
        self.line(&format!("_ = {v}"));
        Ok(())
    }

    /// `$this->x` in a job.
    fn job_property(&mut self, field: &str, ty: &Ty) -> R<(String, Ty)> {
        let Some(job) = self.job else {
            return unsupported("a property read outside a job", field.to_owned());
        };
        let Some((_, _, go)) = job_fields(job).into_iter().find(|(f, _, _)| *f == field) else {
            return unsupported("a job property the IR doesn't list", field.to_owned());
        };
        Ok((
            match ty {
                Ty::Model(_) => job_model_var(&go),
                Ty::Json => format!("cognate_goJob.{go}.Value"),
                _ => format!("cognate_goJob.{go}"),
            },
            ty.clone(),
        ))
    }

    /// `X::dispatch(..)`: the job's data, sent by PHP's rules (`php.Dispatch`).
    fn dispatch(&mut self, path: &str, given: &[(String, E)], send: &JobSend) -> R<()> {
        let name = job_name(path);
        let Some(job) = self.cx.app.jobs.iter().find(|j| j.name == name) else {
            return unsupported("a queued job the IR doesn't list", name.to_owned());
        };
        if !self.cx.jobs.contains(name) {
            return unsupported(OMITTED_JOB, job.php_class.clone());
        }
        self.uses("app/php");
        let mut data = Vec::new();
        for (field, ty, go) in job_fields(job) {
            let Some((_, value)) = given.iter().find(|(f, _)| f == field) else {
                return unsupported(
                    "a queued job sent without a property",
                    format!("{}::${field}", job.php_class),
                );
            };
            let code = match ty {
                Ty::Json => format!("php.JobArray{{Value: {}}}", self.json_value(value)?),
                Ty::Model(model) => {
                    let (code, got) = self.expr(value)?;
                    if got != *ty {
                        return unsupported(
                            "a queued job sent with a model that may be null",
                            format!("{}::${field}", job.php_class),
                        );
                    }
                    let m = self.model(model)?;
                    let (key, go_key, _) = job_model_key(m)?;
                    let base = if is_plain_name(&code) || code.starts_with("(*") {
                        code
                    } else {
                        self.hold(bare(code))
                    };
                    let relations = super::models::loaded_relations_method(m)
                        .map(|method| format!(", Relations: {base}.{method}()"))
                        .unwrap_or_default();
                    format!("php.JobModel[{go_key}]{{Key: {base}.{key}{relations}}}")
                }
                _ => bare(self.expr(value)?.0),
            };
            data.push(format!("{go}: {code}"));
        }
        if job_tenant(self.cx.app, job) {
            self.uses("app/bridgeapp");
            data.push(format!("{JOB_TENANT}: bridgeapp.CurrentTenantKey(r)"));
        }
        let mut how = Vec::new();
        if let Some(c) = send.connection {
            how.push(format!("Connection: php.Ptr({})", quote(c)));
        }
        if let Some(q) = send.queue {
            how.push(format!("Queue: {}", quote(q)));
        }
        if let Some(b) = send.after_commit {
            how.push(format!("AfterCommit: php.Ptr({b})"));
        }
        how.push(format!("At: {}", quote(send.site)));
        let call = format!(
            "php.Dispatch(r, {}{{{}}}, php.JobSend{{{}}})",
            job_type(name),
            data.join(", "),
            how.join(", ")
        );
        self.line(&format!("if err := {call}; err != nil {{"));
        self.depth += 1;
        self.fail_line("err");
        self.depth -= 1;
        self.line("}");
        Ok(())
    }

    /// A job's and a webhook's expressions (`body_worker.rs`).
    fn worker(&mut self, w: &WorkerE) -> R<(String, Ty)> {
        self.uses("app/php");
        Ok(match w {
            WorkerE::Attempts if self.job.is_some() => ("cognate_goAttempt".to_owned(), Ty::Int),
            WorkerE::HashHmac { data, key } => {
                let mut args = Vec::new();
                for x in [data, key] {
                    let (code, ty) = self.expr(x)?;
                    args.push(match ty {
                        Ty::Opt(t) if *t == Ty::Str => bare(code),
                        Ty::Null => "nil".to_owned(),
                        Ty::Str => format!("php.Ptr({})", bare(code)),
                        other => {
                            return unsupported(
                                "hash_hmac() of this kind of value",
                                format!("{other:?}"),
                            );
                        }
                    });
                }
                (
                    self.fallible(format!("php.HashHmac({})", args.join(", "))),
                    Ty::Str,
                )
            }
            WorkerE::TimeShift {
                at,
                seconds,
                factor,
            } => {
                let (at, ty) = self.expr(at)?;
                if ty != Ty::Time {
                    return unsupported("a moved time that may be null", format!("{ty:?}"));
                }
                let (n, _) = self.expr(seconds)?;
                (
                    self.fallible(format!(
                        "php.ShiftTime({}, {}, {factor})",
                        bare(at),
                        bare(n)
                    )),
                    Ty::Time,
                )
            }
            WorkerE::IntListAt {
                list,
                index,
                default,
            } => {
                let list: Vec<String> = list.iter().map(i64::to_string).collect();
                let list = format!("[]int64{{{}}}", list.join(", "));
                let index = bare(self.expr(index)?.0);
                match default {
                    Some(d) => {
                        let (code, _, steps) = self.right_side(d)?;
                        if steps.is_some() {
                            return unsupported(
                                "`??` on a job's list with a default that runs code",
                                describe_e(d),
                            );
                        }
                        let d = bare(code);
                        (format!("php.IntListOr({list}, {index}, {d})"), Ty::Int)
                    }
                    None => (
                        self.fallible(format!("php.IntListAt({list}, {index})")),
                        Ty::Int,
                    ),
                }
            }
            other => {
                return unsupported(
                    "a paths, File or job expression (body_worker)",
                    describe_dbg(other),
                );
            }
        })
    }

    /// Laravel's HTTP client (`php.NewHTTPRequest`): one request with headers, a body or JSON
    /// data, a token and a timeout, and its response.
    fn http(&mut self, h: &HttpE) -> R<(String, Ty)> {
        self.uses("app/php");
        match h {
            HttpE::Send {
                method,
                url,
                options,
                data,
                query,
            } => {
                if query.is_some() {
                    return unsupported("an HTTP client request with a query", *method);
                }
                let url = self.http_text(url)?;
                let mut code = format!("php.NewHTTPRequest({}, {url})", quote(method));
                let mut body = false;
                for o in options {
                    match o {
                        HttpOpt::Headers { headers, filtered } => {
                            for (name, value, _) in headers {
                                let (v, ty) = self.expr(value)?;
                                let v = match ty {
                                    Ty::Opt(t) if *t == Ty::Str => bare(v),
                                    Ty::Null => "nil".to_owned(),
                                    Ty::Str => format!("php.Ptr({})", bare(v)),
                                    other => {
                                        return unsupported(
                                            "an HTTP client header of this kind of value",
                                            format!("{name}: {other:?}"),
                                        );
                                    }
                                };
                                let _ = write!(code, ".Header({}, {v}, {filtered})", quote(name));
                            }
                        }
                        HttpOpt::Body {
                            content,
                            content_type,
                        } => {
                            body = true;
                            let content = self.http_text(content)?;
                            let kind = self.http_text(content_type)?;
                            let _ = write!(code, ".Body({content}, {kind})");
                        }
                        HttpOpt::Token(t) => {
                            let t = self.http_text(t)?;
                            let _ = write!(code, ".Token({t})");
                        }
                        HttpOpt::AcceptJson => code.push_str(".AcceptJSON()"),
                        HttpOpt::AsJson => code.push_str(".AsJSON()"),
                        HttpOpt::Timeout(v, _) => {
                            let v = bare(self.expr(v)?.0);
                            let _ = write!(code, ".Timeout(float64({v}))");
                        }
                        HttpOpt::AsForm => {
                            return unsupported("an HTTP client request sent as a form", *method);
                        }
                        HttpOpt::Retry(_) => {
                            return unsupported("an HTTP client request with retry()", *method);
                        }
                    }
                }
                if let Some(d) = data {
                    if body {
                        return unsupported(
                            "an HTTP client request with withBody() and data",
                            *method,
                        );
                    }
                    let d = self.json_value(d)?;
                    let _ = write!(code, ".Data({d})");
                }
                Ok((
                    self.fallible(format!("{code}.Send(r)")),
                    Ty::Obj(
                        cognate_gen::body::http::RESPONSE.to_owned(),
                        ObjTy::HttpResponse,
                    ),
                ))
            }
            HttpE::JsonHeader(v) => Ok((
                format!("php.JSONHeader({})", self.json_value(v)?),
                Ty::Opt(Box::new(Ty::Str)),
            )),
            HttpE::Response {
                response,
                method,
                arg,
            } => {
                if !matches!(self.lookup(response), Some(Ty::Obj(_, ObjTy::HttpResponse))) {
                    return unsupported(
                        "an HTTP client response that may be null",
                        response.clone(),
                    );
                }
                let (go, ty) = match *method {
                    "successful" => ("Successful", Ty::Bool),
                    "ok" => ("OK", Ty::Bool),
                    "failed" => ("Failed", Ty::Bool),
                    "client_error" => ("ClientError", Ty::Bool),
                    "server_error" => ("ServerError", Ty::Bool),
                    "status" => ("Status", Ty::Int),
                    "body" => ("Body", Ty::Str),
                    "json" => ("JSON", Ty::Json),
                    "header" => ("Header", Ty::Str),
                    other => return unsupported("an HTTP client response's method", other),
                };
                let arg = match arg {
                    Some(a) => self.http_text(a)?,
                    None => String::new(),
                };
                Ok((format!("{}.{go}({arg})", self.go_name(response)), ty))
            }
            HttpE::Pool(_) | HttpE::Pooled { .. } => unsupported("Http::pool()", ""),
        }
    }

    fn http_text(&mut self, e: &E) -> R<String> {
        Ok(bare(self.text(e)?))
    }
}

/// The lines that record a query's with() relations as loaded on `target` (`kind`: "rows" a
/// list, "ptr" a pointer, "val" a model value): php.MarkLoaded / MarkLoadedOne when every path
/// is one relation, else php.MarkLoadedPath for each path, in the order with() names them.
fn mark_lines(
    target: &str,
    kind: &str,
    marks: &str,
    paths: &[Vec<(String, String)>],
) -> Vec<String> {
    let addr = if kind == "val" {
        format!("&{target}")
    } else {
        target.to_owned()
    };
    if paths.iter().all(|p| p.len() == 1) {
        let call = if kind == "rows" {
            "MarkLoaded"
        } else {
            "MarkLoadedOne"
        };
        return vec![format!("php.{call}({addr}, {marks})")];
    }
    paths
        .iter()
        .map(|p| {
            let steps: Vec<String> = p
                .iter()
                .map(|(name, field)| {
                    format!(
                        "php.LoadStep{{Name: {}, Field: {}}}",
                        quote(name),
                        quote(field)
                    )
                })
                .collect();
            format!("php.MarkLoadedPath({addr}, {})", steps.join(", "))
        })
        .collect()
}

/// A JSON column the Go target reads and writes: Eloquent's `array` or `json` cast
/// (`Field::cast`: model:show's, or for a column model:show didn't list the one the model's
/// provable cast set gives), which php.JSONColumn and php.JSONCast follow. Another cast
/// (AsEncryptedArrayObject decrypts, `object` and `collection` read other values, `json:unicode`
/// writes other text) or none (PHP keeps the text) answers 501.
fn plain_json(f: &cognate_gen::ir::Field) -> bool {
    matches!(f.cast.as_deref(), Some("array" | "json"))
}

const JSON_CAST_READ: &str = "a read of a JSON column whose cast isn't `array` or `json`";
const JSON_CAST_WRITE: &str = "a write to a JSON column whose cast isn't `array` or `json`";
const JSON_CAST_SHOWN: &str =
    "a model whose toArray() shows a JSON column whose cast isn't `array` or `json`";

/// How pluck() reads a column whose cast makes another value of what the column holds
/// (`Builder::pluck()` puts each value through the model's attribute): php.PluckAs's last argument,
/// and whether it names a time. `None`: the values are the column's own.
fn plucked(app: &App, f: &cognate_gen::ir::Field) -> R<Option<(String, bool)>> {
    let (go, time) = super::models::field_type(&f.ty, f.nullable);
    Ok(match &f.ty {
        FieldType::Json if f.nullable => Some(("php.JSONColumnPtr".to_owned(), false)),
        FieldType::Json => Some(("php.JSONColumn".to_owned(), false)),
        FieldType::Timestamp | FieldType::DateTime | FieldType::Date => {
            Some((format!("php.AsIs[{go}]"), time))
        }
        FieldType::Enum(name) => {
            let Some(listed) = app.enums.iter().find(|e| &e.name == name) else {
                return unsupported("an enum the IR doesn't list", name.clone());
            };
            let cases: Vec<String> = listed.variants.iter().map(|(_, v)| quote(v)).collect();
            let read = if f.nullable { "CasesOrNull" } else { "Cases" };
            Some((
                format!(
                    "php.{read}({}, {})",
                    quote(&listed.php_class),
                    cases.join(", ")
                ),
                false,
            ))
        }
        _ => None,
    })
}

/// `Class::column: cast` for a JSON column's gap.
fn json_cast_evidence(m: &Model, f: &cognate_gen::ir::Field) -> String {
    let cast = f.cast.as_deref().unwrap_or("no cast");
    format!("{}::{}: {cast}", m.class, model_column(m, &f.name))
}

/// The body type a column's value has (`None`: a column the target doesn't read or write).
fn column_ty(t: &FieldType) -> Option<Ty> {
    Some(match t {
        FieldType::I16 | FieldType::I32 | FieldType::I64 => Ty::Int,
        FieldType::F32 | FieldType::F64 => Ty::Float,
        FieldType::Bool => Ty::Bool,
        FieldType::Timestamp | FieldType::DateTime | FieldType::Date => Ty::Time,
        FieldType::Bytes | FieldType::Json => return None,
        _ => Ty::Str,
    })
}

/// Whether the statements end every path with a return (Go's terminating statements).
fn terminates(stmts: &[S]) -> bool {
    match stmts.last() {
        Some(
            S::Return(_)
            | S::ReturnUnit
            | S::Abort(_)
            | S::AbortWith(..)
            | S::NotTranslated(_)
            | S::Next
            | S::ReturnNextResponse(_),
        ) => true,
        Some(S::InTenant { body, .. }) => terminates(body),
        Some(S::App(a)) => match &**a {
            AppS::Return(_) | AppS::ReturnVoid | AppS::ReturnResponse(_) | AppS::Throw(_) => true,
            AppS::InTenant { body, .. } => terminates(body),
            _ => false,
        },
        Some(S::If {
            branches,
            otherwise: Some(o),
        }) => branches.iter().all(|(_, b)| terminates(b)) && terminates(o),
        _ => false,
    }
}

fn describe_s(s: &S) -> String {
    let text = format!("{s:?}");
    text.split(['(', ' ', '{']).next().unwrap_or("").to_owned()
}

/// The variant's name of a value's Debug text.
fn describe_dbg(v: &impl std::fmt::Debug) -> String {
    let text = format!("{v:?}");
    text.split(['(', ' ', '{']).next().unwrap_or("").to_owned()
}

fn describe_e(e: &E) -> String {
    let text = format!("{e:?}");
    let head: String = text.chars().take(80).collect();
    head.split(['(', ' ', '{']).next().unwrap_or("").to_owned()
}

/// The Go file of a module of handlers.
pub(super) fn module_file(header: &str, m: &HandlerModule, functions: &[Rendered]) -> String {
    let mut imports = BTreeSet::new();
    for f in functions {
        imports.extend(f.imports.iter().cloned());
    }
    let mut s = format!("{header}\n");
    let _ = writeln!(s, "// Handlers for `{}`.\n", m.php_class);
    s.push_str("package handlers\n\n");
    s.push_str(&golang::imports(&imports));
    for f in functions {
        s.push('\n');
        s.push_str(&f.code);
    }
    s
}

#[cfg(test)]
mod model_branch_tests {
    use super::*;
    use cognate_gen::body::app::DispatchArm;
    use cognate_gen::php_ir::{ClassKind, ClassRef};

    fn render(check: impl FnOnce(&mut Gen<'_, '_>)) {
        let cx = Ctx {
            app: &App::default(),
            views: &BTreeSet::new(),
            inputs: &BTreeSet::new(),
            functions: &BTreeMap::new(),
            jobs: &BTreeSet::new(),
            all_gaps: false,
        };
        check(&mut Gen::new(&cx));
    }

    #[test]
    fn widening_keeps_a_nullable_integer_until_the_guard_reads_it() {
        render(|g| {
            let ty = Ty::Opt(Box::new(Ty::Int));
            g.declare("count", ty.clone());
            let field = E::Var("count".into(), ty.clone());
            let widened = E::App(Box::new(AppE::Widen(Box::new(field), true)));
            assert_eq!(g.expr(&widened).unwrap().1, ty);
            let (code, ty) = g.php_op("checked", &[widened]).unwrap();
            assert_eq!(ty, Ty::Int);
            assert_eq!(code, "(*count)");
        });
    }

    #[test]
    fn either_arm_can_be_an_empty_model_list() {
        let models = Ty::Models("Book".into());
        let list = E::App(Box::new(AppE::Php {
            op: "cloned",
            args: vec![E::Var("books".into(), models.clone())],
        }));
        let empty = E::App(Box::new(AppE::Php {
            op: "empty_vec",
            args: vec![],
        }));
        for (a, b) in [(&empty, &list), (&list, &empty)] {
            render(|g| {
                g.declare("books", models.clone());
                let (_, ty) = g.if_else(&E::Bool(true), a, b).unwrap();
                assert_eq!(ty, models);
                assert!(g.out.contains("[]models.Book{}"), "{}", g.out);
                assert!(g.out.contains("slices.Clone(books)"), "{}", g.out);
            });
        }
    }

    #[test]
    fn a_guarded_write_uses_the_model_behind_the_pointer() {
        render(|g| {
            let opt = Ty::OptModel("Book".into());
            g.declare("book", opt.clone());
            let read = AppS::Effect(E::Var("book".into(), Ty::Model("Book".into())));
            g.stmt(&S::App(Box::new(AppS::MustSome {
                var: "book".into(),
                method: "save".into(),
                body: vec![S::App(Box::new(read))],
            })))
            .unwrap();
            assert!(g.out.contains("php.MustSome(book, \"save\")"), "{}", g.out);
            assert!(g.out.contains("*book"), "{}", g.out);
            assert_eq!(g.lookup("book"), Some(&opt));
            assert_eq!(g.go_name("book"), "book");
        });
    }

    #[test]
    fn array_writes_use_php_keys_and_the_union_keeps_the_left_value() {
        render(|g| {
            g.declare("items", Ty::Json);
            let items = || E::Var("items".into(), Ty::Json);
            let set = AppS::JsonSet {
                var: "items".into(),
                keys: vec![None, Some(E::Str("name".into()))],
                value: E::Str("blue".into()),
            };
            g.stmt(&S::App(Box::new(set))).unwrap();
            let (_, ty) = g.php_op("json_union", &[items(), items()]).unwrap();
            assert_eq!(ty, Ty::Json);
            assert!(g.out.contains("phprt.AppendKey, phprt.FromJSON("));
            assert!(g.out.contains("phprt.SetPath(phprt.FromJSON(items)"));
            assert!(g.out.contains("phprt.Add(phprt.FromJSON(items)"));
            assert_eq!(g.out.matches("phprt.Catch(").count(), 2);
            assert!(g.out.contains("phprt.Catch(func() any {\n\t\treturn "));
        });
    }

    #[test]
    fn a_binding_failure_belongs_only_to_the_selected_class() {
        render(|g| {
            let iface = ClassRef {
                fqn: "App\\Tool".into(),
                kind: ClassKind::Interface,
                module: "tools".into(),
                name: "Tool".into(),
                mutable: false,
            };
            let ok = ClassRef {
                fqn: "App\\Pen".into(),
                name: "Pen".into(),
                kind: ClassKind::Class,
                ..iface.clone()
            };
            let fail = DispatchArm::Fail("Exception".into(), "missing".into());
            let arms = [
                ("app\\pen".into(), DispatchArm::Build(ok)),
                ("app\\ink".into(), fail),
            ];
            g.class_dispatch(&E::Str("App\\Pen".into()), &iface, &arms)
                .unwrap();
            assert!(g.out.contains("php.StrToLower("), "{}", g.out);
            assert!(g.out.contains("return services.NewPen(rt)"), "{}", g.out);
            assert!(g.out.contains("phprt.Throw(\"Exception\", \"missing\")"));
        });
    }
}
