//! The handlers that may answer 501 at run time after their first write. A 501 for a value of the
//! request comes before it (`body_reads.rs`). What only the statements after a write can know (a
//! computed value, a row they read, a function they call) still stops there, with the rows
//! written: the report names each such handler and its routes in `details.stops_after_write`, with
//! the place and the reason. No status changes: PHP's own answer is translated.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::{AppFn, Body, E, HParam, S, Translated, Ty};
use crate::ir::{App, Driver, FieldType, Handler, Model};
use crate::report::{Kind, Report, Status};
use crate::service_stops::{Island, Services};
use crate::sifted::{self, Sift};

#[path = "late_texts.rs"]
mod texts;

/// The key of the reasons in a unit's `details`.
pub const DETAIL: &str = "stops_after_write";

/// What a statement of a body does, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// It calls one of the app's functions, by its generated name.
    Call(String),
    /// It runs a member of the app's services.
    Service(String),
    /// It takes what a member of the services returns, as text or (`json`) as an array.
    Result { member: String, json: bool },
    /// It runs PHP code over PHP's values, the services it calls apart.
    Island(Island),
    /// It sends a queued job, by its name: on the `sync` queue it runs in the request.
    Job(String),
    /// It sends a request with Laravel's HTTP client.
    Http,
    /// It reads rows of a model, or of the relation `path` of one.
    Rows { model: String, path: String },
    /// It compares a value, a `text` or any other one, with an integer column of `bits` bits.
    Key { text: bool, bits: i64 },
    /// It queries the connection the setting `key` names. `early`: as below.
    Connection { key: String, early: bool },
    /// It may answer 501. `early`: the same check runs before the body's first write too.
    Stop {
        why: String,
        early: bool,
        proof: Proof,
    },
}

/// Why a [`Step::Stop`] never happens, where the app leaves its routes to PHP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    None,
    /// Its values never get there.
    Never,
    /// The app runs on one PHP version, whose answer the code gives.
    OneVersion,
}

impl Proof {
    pub(crate) fn of(op: &str, args: &[E]) -> Self {
        match op {
            "int_arithmetic" if args.first().is_some_and(crate::int_range::stays) => Self::Never,
            // Only a float is a key PHP's versions tell apart.
            "json_get_key" | "json_index" if args.get(1).is_some_and(no_float) => Self::Never,
            "json_int" | "float_text" | "opt_float_text" | "implode" | "json_get_key"
            | "json_index" => Self::OneVersion,
            _ => Self::None,
        }
    }
}

/// Whether `key` is text, an integer or null by its type.
fn no_float(key: &E) -> bool {
    match key {
        E::Str(_) | E::Int(_) | E::Null | E::Locale | E::DefaultLocale | E::ToText(_) => true,
        E::Var(_, ty) | E::Field(_, _, ty) => {
            let ty = match ty {
                Ty::Opt(ty) => &**ty,
                ty => ty,
            };
            matches!(ty, Ty::Str | Ty::Int)
        }
        E::ToJson(x) | E::Some(x) => no_float(x),
        _ => false,
    }
}

/// A PHP statement of a body.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub line: u32,
    /// It may write, a call of one of the app's functions apart.
    pub writes: bool,
    /// Its write may come before its other steps.
    pub first: bool,
    /// The next statement may run after what it wrote.
    pub flows: bool,
    pub steps: Vec<Step>,
}

/// Why the runtime operation `op` may answer 501; `None` for one that doesn't on either target.
pub(crate) fn why(op: &str) -> Option<&'static str> {
    Some(match op {
        "int_from_text" | "opt_int_from_text" | "bind_int" | "bind_opt_int" | "json_int"
        | "sent_or_int" => "a value for an integer column that isn't written as a whole number",
        "enum_from_text" | "opt_enum_from_text" => "text that is no case of the column's enum",
        "date_from_text"
        | "opt_date_from_text"
        | "date_cast_from_text"
        | "opt_date_cast_from_text"
        | "uncast_time_text"
        | "opt_uncast_time_text" => "a date in a form the generated code doesn't read",
        "hash_make" | "hash_check" | "hashed_fits" | "opt_hashed_fits" => {
            "a text over 72 bytes to hash"
        }
        "sent" | "sent_int" | "sent_opt_int" | "sent_text" | "sent_opt_text" | "sent_bool"
        | "sent_opt_bool" | "input_text_or" | "bind_text" | "bind_opt_text" => {
            "a value of the request in another type than the code reads"
        }
        "trans_text" => "a translation key that names a group of lines, read as text",
        "int_arithmetic" => "an integer operation whose result may leave the integers",
        "in_array_loose" => "`in_array()` of two arrays without `strict`",
        "mb_strtolower" | "mb_strtoupper" => "a letter whose case PHP versions change differently",
        "int_key" | "key_text" | "text_int_key" | "json_get_key" | "json_index" => sifted::KEY,
        "where_opt_text" | "where_opt_int" | "where_opt_int_text" => {
            "a list where a query compares with one value"
        }
        "float_text" | "opt_float_text" | "implode" => {
            "a number whose text PHP versions write differently"
        }
        "tiny_read" | "opt_tiny_read" => "a stored value that isn't an integer",
        "decimal_sent" | "opt_decimal_sent" | "float_sent" | "opt_float_sent" => {
            "a number its column doesn't give back as PHP's model holds it"
        }
        "fits_char" | "opt_fits_char" => "text a CHAR column doesn't give back",
        "fits_decimal" | "opt_fits_decimal" => "a number of more digits than its DECIMAL column",
        "pivot_attach" | "pivot_detach" | "pivot_sync" | "pivot_keep" | "pivot_toggle" => {
            "ids that aren't written as whole numbers"
        }
        _ => return None,
    })
}

pub(crate) struct Look<'a> {
    app: &'a App,
    /// Why the target's HTTP client may answer 501, if it may.
    http: Option<&'a str>,
    fns: BTreeMap<&'a str, &'a AppFn>,
    /// Where the services may stop, when that is looked for.
    services: Option<Services<'a>>,
    /// The services' members whose numbers no body asks more of than INF answers.
    unread: BTreeSet<String>,
}

/// What a walk through a body found.
#[derive(Default)]
struct Seen<'a> {
    reasons: Vec<String>,
    lines_checked: bool,
    /// The functions and jobs being walked, each with whether rows were written at its call.
    open: BTreeSet<(&'a str, bool)>,
}

impl<'a> Look<'a> {
    pub(crate) fn new(app: &'a App, http: Option<&'a str>) -> Self {
        let services = app.bridge.leaves_routes.then(|| {
            let mut islands = Vec::new();
            for stmts in bodies(app) {
                for step in crate::body::steps(stmts) {
                    if let Step::Island(island) = step {
                        islands.push(island);
                    }
                }
            }
            let mut services = Services::of(app, &islands);
            for (island, texts) in texts::of_islands(app, &services) {
                services.give(island, texts);
            }
            services
        });
        let unread = match &services {
            Some(_) => crate::number_use::unread(&bodies(app)),
            None => BTreeSet::new(),
        };
        Look {
            app,
            http,
            fns: app.app_fns.iter().map(|f| (f.rust.as_str(), f)).collect(),
            services,
            unread,
        }
    }

    pub(crate) fn app(&self) -> &'a App {
        self.app
    }

    /// The app's function of that generated name.
    pub(crate) fn function(&self, name: &str) -> Option<&'a AppFn> {
        self.fns.get(name).copied()
    }

    /// Why `step` itself may stop, not what it calls.
    pub(crate) fn reasons(&self, step: &Step) -> Vec<String> {
        match step {
            Step::Call(_) | Step::Job(_) => Vec::new(),
            Step::Http => self.http.map(str::to_owned).into_iter().collect(),
            Step::Service(_) | Step::Result { .. } | Step::Island(_) => self.service(step),
            Step::Rows { model, path } => self.stored(model, path).into_iter().collect(),
            Step::Key { text, bits } => sifted::key_stops(self.app.driver, *text, *bits)
                .then(|| sifted::KEY.to_owned())
                .into_iter()
                .collect(),
            Step::Connection { key, .. } => self.connection(key).into_iter().collect(),
            Step::Stop { proof, .. } if self.proven(*proof) => Vec::new(),
            Step::Stop { why, .. } => vec![why.clone()],
        }
    }

    /// Why a step that runs or reads the services may stop.
    fn service(&self, step: &Step) -> Vec<String> {
        match (step, &self.services) {
            (Step::Service(member), None) => vec![format!("a call of `{member}`, which may stop")],
            (Step::Service(member), Some(s)) => s.member(member),
            (Step::Result { member, json }, Some(s)) => {
                s.result(member, *json && !self.unread.contains(member))
            }
            (Step::Island(island), Some(s)) => s.island(island),
            _ => Vec::new(),
        }
    }

    /// Whether a stop with this proof never happens. An app that answers 501 itself reports every
    /// one.
    fn proven(&self, proof: Proof) -> bool {
        self.services.is_some()
            && match proof {
                Proof::None => false,
                Proof::Never => true,
                Proof::OneVersion => self.app.php_versions.minors.len() == 1,
            }
    }

    /// Walks `parts` of `file`, entered with rows `written` or not. Returns whether it may have
    /// written any.
    fn walk(&self, file: &str, parts: &'a [Part], mut written: bool, seen: &mut Seen<'a>) -> bool {
        let entered = written;
        let mut wrote = written;
        for part in parts {
            let mut now = written || part.first;
            let at = format!("{file}:{}", part.line);
            for step in &part.steps {
                match step {
                    Step::Call(name) => now |= self.call(name, &at, now, seen),
                    // On a queue the job's own row is written.
                    Step::Job(name) => {
                        self.job(name, now, seen);
                        now = true;
                    }
                    Step::Http if now => {
                        if let Some(why) = self.http {
                            seen.add(&at, why);
                        }
                    }
                    Step::Service(_) | Step::Result { .. } | Step::Island(_) if now => {
                        for why in self.service(step) {
                            seen.add(&at, &why);
                        }
                    }
                    Step::Rows { model, path } if now => {
                        if let Some(why) = self.stored(model, path) {
                            seen.add(&at, &why);
                        }
                    }
                    Step::Stop { proof, .. } if self.proven(*proof) => {}
                    // A check before the body's own first write comes after its caller's.
                    Step::Stop { why, .. }
                        if seen.lines_checked
                            && seen.open.is_empty()
                            && Some(why.as_str()) == self::why("trans_text") => {}
                    Step::Connection { key, early } if now && (entered || !early) => {
                        if let Some(why) = self.connection(key) {
                            seen.add(&at, &why);
                        }
                    }
                    Step::Stop { why, early, .. } if now && (entered || !early) => {
                        seen.add(&at, why)
                    }
                    _ => {}
                }
            }
            now |= part.writes;
            wrote |= now;
            if part.flows {
                written = now;
            }
        }
        wrote
    }

    fn call(&self, name: &str, at: &str, written: bool, seen: &mut Seen<'a>) -> bool {
        let Some((&name, f)) = self.fns.get_key_value(name) else {
            return false;
        };
        if written && f.cut.is_some() {
            seen.add(
                at,
                &format!("a call of `{}`, which isn't translated in full", f.key),
            );
        }
        if !seen.open.insert((name, written)) {
            return false;
        }
        let wrote = self.walk(file_of(&f.source), &f.parts, written, seen);
        seen.open.remove(&(name, written));
        wrote
    }

    /// What the job `name` does: its `handle()`, then its `failed()`, after what that wrote.
    fn job(&self, name: &str, written: bool, seen: &mut Seen<'a>) {
        let Some(j) = self.app.jobs.iter().find(|j| j.name == name) else {
            return;
        };
        if !seen.open.insert((j.name.as_str(), written)) {
            return;
        }
        let file = file_of(&j.source);
        let wrote = self.walk(file, &j.parts, written, seen);
        self.walk(file, &j.failed_parts, wrote, seen);
        seen.open.remove(&(j.name.as_str(), written));
    }

    /// Why a query on the connection the setting `key` names may stop: nothing where the app
    /// checks the name when it starts.
    fn connection(&self, key: &str) -> Option<String> {
        let checked = &self.app.bridge.start_connections;
        (!checked.iter().any(|k| k == key)).then(|| {
            format!("the connection `config('{key}')` names, which the environment may change")
        })
    }

    /// Why a row of `model` (of its relation `path`) may stop when it is read: a column whose
    /// stored text the generated model checks.
    fn stored(&self, model: &str, path: &str) -> Option<String> {
        let find = |name: &str| self.app.models.iter().find(|m| m.name == name);
        let mut models: Vec<&Model> = vec![find(model)?];
        for step in path.split('.').filter(|s| !s.is_empty()) {
            let relation = models.last()?.relations.iter().find(|r| r.field == step)?;
            models.push(find(&relation.target)?);
        }
        // The relation's own models: the one it starts from was read before.
        models
            .iter()
            .skip(usize::from(models.len() > 1))
            .find_map(|m| {
                m.fields.iter().find_map(|f| {
                    let date = self.app.driver == Driver::Sqlite
                        && f.ty == FieldType::Date
                        && f.cast.is_some();
                    (!f.hidden && (f.sqlite_tiny || date)).then(|| {
                        let column = f.column.as_ref().unwrap_or(&f.name);
                        format!(
                            "a stored `{}.{column}` in a form PHP doesn't write",
                            m.table
                        )
                    })
                })
            })
    }
}

/// What [`Look::stops`] found.
#[derive(Default)]
struct Stops {
    seen: Seen<'static>,
    /// The functions and jobs looked at.
    open: BTreeSet<String>,
}

impl Look<'_> {
    /// Every 501 `stmts`, at `source`, may answer, with what they call.
    fn stops(&self, source: &str, stmts: &[S], found: &mut Stops) {
        self.stops_at(source, crate::body::steps(stmts), found);
    }

    fn stops_at(&self, source: &str, steps: Vec<Step>, found: &mut Stops) {
        for step in steps {
            match step {
                Step::Call(name) => {
                    let Some(f) = self.fns.get(name.as_str()) else {
                        continue;
                    };
                    if f.cut.is_some() {
                        let why = format!("a call of `{}`, which isn't translated in full", f.key);
                        found.seen.add(source, &why);
                    }
                    if found.open.insert(name)
                        && let Ok(body) = &f.body
                    {
                        self.stops(&f.source, body, found);
                    }
                }
                // On the `sync` queue it runs in the request.
                Step::Job(name) => {
                    let Some(j) = self.app.jobs.iter().find(|j| j.name == name) else {
                        continue;
                    };
                    if found.open.insert(format!("job {name}")) {
                        let failed = j.failed.iter().map(|(_, body)| body);
                        for body in j.body.iter().chain(failed) {
                            self.stops(&j.source, body, found);
                        }
                    }
                }
                step => {
                    for why in self.reasons(&step) {
                        found.seen.add(source, &why);
                    }
                }
            }
        }
    }
}

/// The settings that name the connection of a query the app's requests may run.
pub(crate) fn connection_settings(app: &App) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for stmts in bodies(app) {
        for step in crate::body::steps(stmts) {
            if let Step::Connection { key, .. } = step {
                keys.insert(key);
            }
        }
    }
    keys
}

/// The bodies the app's requests may run, a job's too: on the `sync` queue it runs in one.
pub(crate) fn bodies(app: &App) -> Vec<&[S]> {
    let mut out: Vec<&[S]> = Vec::new();
    for h in app.handlers.iter().flat_map(|m| &m.handlers) {
        if let Body::Translated(t) = &h.body {
            out.push(&t.stmts);
        }
    }
    for f in &app.app_fns {
        out.push(f.body.as_deref().unwrap_or_default());
    }
    for m in &app.middleware {
        out.push(m.body.as_deref().unwrap_or_default());
    }
    for j in &app.jobs {
        let failed = j.failed.iter().map(|(_, body)| body);
        for body in j.body.iter().chain(failed) {
            out.push(body);
        }
    }
    out
}

/// The translated middleware of a route.
pub(crate) fn translated_middleware<'a>(
    app: &'a App,
    r: &'a crate::ir::Route,
) -> impl Iterator<Item = &'a crate::ir::MiddlewareStub> {
    r.middleware.iter().filter_map(move |m| {
        let crate::ir::MiddlewareRef::Stub(path) = m else {
            return None;
        };
        let module = path.split("::").next()?;
        app.middleware
            .iter()
            .find(|m| m.module == module && m.body.is_some())
    })
}

/// Whether one of a route's middleware is only a stub.
pub(crate) fn has_untranslated_middleware(app: &App, r: &crate::ir::Route) -> bool {
    r.middleware.iter().any(|m| {
        let crate::ir::MiddlewareRef::Stub(path) = m else {
            return false;
        };
        let module = path.split("::").next().unwrap_or(path);
        let mut stubs = app.middleware.iter().filter(|m| m.module == module);
        stubs.any(|m| m.body.is_none())
    })
}

/// The translated handler of that name.
pub(crate) fn translated_handler<'a>(
    app: &'a App,
    module: &str,
    function: &str,
) -> Option<(&'a Handler, &'a Translated)> {
    let handlers = app.handlers.iter().filter(|m| m.module == module);
    handlers
        .flat_map(|m| &m.handlers)
        .filter(|h| h.function == function)
        .find_map(|h| match &h.body {
            Body::Translated(t) => Some((h, t)),
            Body::Stub(_) => None,
        })
}

/// Why a route's translated code may answer 501 to some request, by `connector::route_id`: the
/// steps [`found`] looks at, wherever they are, in the middleware too. `http`: as there. What the
/// look at the request settles before the code runs ([`sifted`]) isn't one.
pub fn anywhere(app: &App, http: Option<&str>) -> BTreeMap<String, Vec<String>> {
    let look = Look::new(app, http);
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    visit_routes(app, |id, module, function, r, _| {
        let mut found = Stops::default();
        for m in translated_middleware(app, r) {
            let source = m.source.as_deref().unwrap_or(&m.php_class);
            look.stops(source, m.body.as_deref().unwrap_or_default(), &mut found);
        }
        let mut reasons = found.seen.reasons;
        if let Some((h, t)) = translated_handler(app, module, function) {
            let sift = Sift::new(app.driver, &id, &t.params, &t.stmts);
            let steps = crate::body::steps_but(&t.stmts, &|v| sift.probe(v).is_some());
            let mut found = Stops::default();
            look.stops_at(h.source.as_deref().unwrap_or(&h.php), steps, &mut found);
            reasons.extend(found.seen.reasons);
        }
        if !reasons.is_empty() {
            out.insert(id, reasons);
        }
    });
    out
}

/// The routes whose request is read, by `connector::route_id`: by the handler, a translated
/// middleware or the `web` group's CSRF check.
pub(crate) fn reads_input(app: &App) -> BTreeSet<String> {
    let handlers: BTreeSet<(&str, &str)> = app
        .handlers
        .iter()
        .flat_map(|m| m.handlers.iter().map(move |h| (m.module.as_str(), h)))
        .filter(|(_, h)| {
            let Body::Translated(t) = &h.body else {
                return false;
            };
            t.params
                .iter()
                .any(|p| matches!(p, HParam::Request { .. } | HParam::Valid { .. }))
        })
        .map(|(module, h)| (module, h.function.as_str()))
        .collect();
    let mut out = BTreeSet::new();
    visit_routes(app, |id, module, function, r, _| {
        let checked = app.routes.web.iter().any(|w| std::ptr::eq(w, r))
            && r.methods
                .iter()
                .any(|m| !matches!(m.as_str(), "GET" | "HEAD" | "OPTIONS"));
        if checked
            || handlers.contains(&(module, function))
            || translated_middleware(app, r).any(|m| m.uses.input)
        {
            out.insert(id);
        }
    });
    out
}

/// The routes that take the body as it came, whatever its type: a disk's signed upload.
pub(crate) fn takes_raw_body(app: &App) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    visit_routes(app, |id, module, function, _, _| {
        if module == "storage" && function.starts_with("receive_") {
            out.insert(id);
        }
    });
    out
}

impl Seen<'_> {
    fn add(&mut self, at: &str, why: &str) {
        let text = format!("{at}: {why}");
        if !self.reasons.contains(&text) {
            self.reasons.push(text);
        }
    }
}

/// PHP middleware may already have written by the time the handler runs. Keep this
/// route-specific: another registration of the same handler may have no middleware.
fn writer<'a>(app: &'a App, r: &crate::ir::Route) -> Option<&'a str> {
    r.middleware.iter().find_map(|m| {
        let crate::ir::MiddlewareRef::Stub(path) = m else {
            return None;
        };
        let module = path.split("::").next()?;
        app.writing_middleware.get(module).map(String::as_str)
    })
}

fn registrations(app: &App) -> impl Iterator<Item = &crate::ir::Route> {
    app.routes
        .web
        .iter()
        .chain(&app.routes.api)
        .chain(&app.routes.plain)
}

/// Matched route IDs to refuse after the connector check and before application middleware.
/// A guard prefix still runs when it cannot follow a middleware write.
pub fn early_routes(app: &App) -> BTreeSet<String> {
    let mut stubs = BTreeMap::new();
    for module in &app.handlers {
        for h in &module.handlers {
            let whole = match &h.body {
                Body::Stub(_) => true,
                Body::Translated(t) if t.cut.is_some() => false,
                _ => continue,
            };
            stubs.insert((module.module.as_str(), h.function.as_str()), whole);
        }
    }
    let mut ids = BTreeSet::new();
    each_registration(app, |id, module, function, writes, unavailable| {
        if unavailable
            || stubs
                .get(&(module, function))
                .is_some_and(|whole| *whole || writes)
        {
            ids.insert(id);
        }
    });
    ids
}

/// Visit the handler that actually owns each PHP registration. Two registrations of
/// the same handler need not have the same middleware.
pub(crate) fn each_registration(app: &App, mut visit: impl FnMut(String, &str, &str, bool, bool)) {
    visit_routes(app, |id, module, function, r, unavailable| {
        visit(id, module, function, writer(app, r).is_some(), unavailable);
    });
}

pub(crate) fn visit_routes(
    app: &App,
    mut visit: impl FnMut(String, &str, &str, &crate::ir::Route, bool),
) {
    for r in registrations(app) {
        let id = |methods: &[String], uri: &str| {
            crate::connector::route_id(methods, r.domain.as_deref(), uri)
        };
        match &r.target {
            crate::ir::RouteTarget::Handler { module, function } => {
                visit(id(&r.methods, &r.php_uri), module, function, r, false);
            }
            crate::ir::RouteTarget::Dispatch { function } => {
                if let Some(d) = app.dispatchers.iter().find(|d| &d.function == function) {
                    for c in &d.candidates {
                        if let Some((_, uri)) = c.php_route.split_once(' ') {
                            visit(
                                id(&c.methods, uri),
                                &c.module,
                                &c.function,
                                r,
                                c.not_here.is_some(),
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A direct translation key the route can read before a middleware writes.
#[derive(Clone, PartialEq, Eq)]
pub enum KeyPart {
    Literal(String),
    Input(String, String),
    Query(String, String),
    QueryText(String, String),
}

fn key_parts(key: &crate::body::E, out: &mut Vec<KeyPart>) -> Option<()> {
    use crate::body::{AppE, E};
    match key {
        E::Str(text) => out.push(KeyPart::Literal(text.clone())),
        E::UnwrapOr(read, default) => {
            let (E::App(q), E::Str(d)) = (&**read, &**default) else {
                return None;
            };
            let AppE::QueryParam(k) = &**q else {
                return None;
            };
            out.push(KeyPart::QueryText(k.clone(), d.clone()));
        }
        E::Format(parts) => {
            for part in parts {
                key_parts(part, out)?;
            }
        }
        E::App(a) => {
            let AppE::Php { op, args } = &**a else {
                return None;
            };
            match (*op, args.as_slice()) {
                ("query_cast", [E::App(q), E::Str(d)]) => {
                    let AppE::QueryParam(k) = &**q else {
                        return None;
                    };
                    out.push(KeyPart::Query(k.clone(), d.clone()));
                }
                ("json_text" | "plain_text", [E::App(sent)]) => {
                    let AppE::Php { op, args } = &**sent else {
                        return None;
                    };
                    let (read, default) = match (*op, args.as_slice()) {
                        ("sent_value", [E::App(read)]) => (read, String::new()),
                        ("sent_or", [E::App(read), E::Str(d)]) => (read, d.clone()),
                        _ => return None,
                    };
                    let AppE::InputValue(k) = &**read else {
                        return None;
                    };
                    out.push(KeyPart::Input(k.clone(), default));
                }
                _ => return None,
            }
        }
        _ => return None,
    }
    Some(())
}

/// Keep the in-body probe for other registrations. A middleware that selects
/// the language or changes input makes the line unknowable at route entry.
pub fn early_lines(app: &App) -> BTreeMap<String, Vec<Vec<KeyPart>>> {
    use crate::body::{
        E,
        walk::{Visit, each_call_in_stmts},
    };
    let mut routes = BTreeMap::new();
    if app.writing_middleware.is_empty() {
        return routes;
    }
    let mut handlers = BTreeMap::new();
    for module in &app.handlers {
        for h in &module.handlers {
            let Body::Translated(t) = &h.body else {
                continue;
            };
            if t.cut.is_some() || crate::body::sets_request_locale(&t.stmts) {
                continue;
            }
            let mut keys = Vec::new();
            let mut complete = true;
            each_call_in_stmts(&t.stmts, &mut |v| {
                let Visit::Op {
                    op: "trans_text",
                    args,
                } = v
                else {
                    return;
                };
                let mut key = Vec::new();
                if let [
                    E::Trans {
                        key: k,
                        locale: None,
                        ..
                    },
                ] = args
                    && key_parts(k, &mut key).is_some()
                    && key.iter().any(|p| !matches!(p, KeyPart::Literal(_)))
                {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                } else {
                    complete = false;
                }
            });
            // Never turn a conditional line or a read of merged input into an
            // unconditional refusal at route entry.
            if complete
                && !keys.is_empty()
                && t.stmts.iter().all(|s| {
                    use crate::body::{AppS, S};
                    match s {
                        S::Let { .. } | S::Expr(_) | S::Assign { .. } | S::Return(_) => true,
                        S::App(a) => matches!(
                            &**a,
                            AppS::Effect(_)
                                | AppS::Return(_)
                                | AppS::ReturnResponse(_)
                                | AppS::Write { .. }
                        ),
                        _ => false,
                    }
                })
                && !format!("{:?}", t.stmts).contains("IfElse(")
            {
                handlers.insert((module.module.as_str(), h.function.as_str()), keys);
            }
        }
    }
    if handlers.is_empty() {
        return routes;
    }
    let changed: BTreeSet<_> = app
        .middleware
        .iter()
        .filter_map(|m| {
            let body = m.body.as_deref()?;
            crate::body::sets_request_locale(body).then_some(m.module.as_str())
        })
        .collect();
    visit_routes(app, |id, module, function, r, unavailable| {
        if !unavailable && let Some(keys) = handlers.get(&(module, function))
            && writer(app, r).is_some()
            && !r.middleware.iter().any(|m| matches!(m, crate::ir::MiddlewareRef::Stub(path) if changed.contains(path.split("::").next().unwrap_or(path))))
        {
            routes.insert(id, keys.clone());
        }
    });
    routes
}

/// `source` without its line.
fn file_of(source: &str) -> &str {
    source.rsplit_once(':').map_or(source, |(file, _)| file)
}

/// The reasons of each handler and queued job that has any, and of the handler's routes, by unit.
/// `http`: why the target's HTTP client may answer 501, if it may.
pub fn found(app: &App, http: Option<&str>) -> BTreeMap<String, Vec<String>> {
    let look = Look::new(app, http);
    let lines = early_lines(app);
    let mut writers = BTreeMap::new();
    for r in registrations(app) {
        if let Some(middleware) = writer(app, r) {
            writers.insert(format!("{} {}", r.methods.join("|"), r.php_uri), middleware);
            if let crate::ir::RouteTarget::Dispatch { function } = &r.target
                && let Some(d) = app.dispatchers.iter().find(|d| &d.function == function)
            {
                for c in &d.candidates {
                    writers.insert(c.php_route.clone(), middleware);
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for h in app.handlers.iter().flat_map(|m| &m.handlers) {
        let Body::Translated(t) = &h.body else {
            continue;
        };
        let source = h.source.as_deref().unwrap_or(&h.php);
        let mut seen = Seen::default();
        let file = file_of(source);
        look.walk(file, &t.parts, false, &mut seen);
        if !seen.reasons.is_empty() {
            for r in &h.routes {
                out.insert(format!("route:{r}"), seen.reasons.clone());
            }
            out.insert(format!("handler:{}", h.php), seen.reasons);
        }
        if t.cut.is_some() {
            continue;
        }
        for route in &h.routes {
            let Some(middleware) = writers.get(route) else {
                continue;
            };
            let mut after = Seen {
                lines_checked: lines.contains_key(route),
                ..Seen::default()
            };
            look.walk(file, &t.parts, true, &mut after);
            for gap in &t.runtime_gaps {
                after.add(gap.location.as_deref().unwrap_or(source), &gap.construct);
            }
            if !after.reasons.is_empty() {
                out.insert(
                    format!("route:{route}"),
                    after
                        .reasons
                        .into_iter()
                        .map(|why| format!("after middleware `{middleware}` may write: {why}"))
                        .collect(),
                );
            }
        }
    }
    for j in app.jobs.iter().filter(|j| j.body.is_some()) {
        let mut seen = Seen::default();
        look.job(&j.name, false, &mut seen);
        if !seen.reasons.is_empty() {
            out.insert(format!("job:{}", j.php_class), seen.reasons);
        }
    }
    out
}

/// Writes what [`found`] gives into the report, but for a unit that answers 501 as a whole. No
/// unit's status or count changes.
pub fn note(report: &mut Report, found: &BTreeMap<String, Vec<String>>) {
    for unit in &mut report.units {
        if matches!(unit.status, Status::Generated | Status::Partial)
            && unit.details.get("body").and_then(|b| b.as_str()) != Some("stub")
            && let Some(reasons) = found.get(&unit.id)
        {
            unit.details
                .insert(DETAIL.to_owned(), serde_json::json!(reasons));
        }
    }
}

/// The routes with a reason, for the summary the command prints.
pub(crate) fn summary(report: &Report) -> String {
    let mut lines = String::new();
    let mut routes = 0;
    for unit in report.units.iter().filter(|u| u.kind == Kind::Route) {
        let Some(reasons) = unit.details.get(DETAIL).and_then(|d| d.as_array()) else {
            continue;
        };
        routes += 1;
        let reasons: Vec<&str> = reasons.iter().filter_map(|r| r.as_str()).collect();
        lines += &format!("  {}: {}\n", unit.id, reasons.join("; "));
    }
    if routes == 0 {
        return lines;
    }
    format!(
        "may answer 501 after their first write, with what they wrote kept: {routes} routes\n{lines}"
    )
}
