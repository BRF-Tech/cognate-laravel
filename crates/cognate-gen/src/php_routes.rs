//! Which of the app's routes PHP answers (docs/generate.md, "Routes left to PHP").
//!
//! A route is the generated app's only when no request can get a 501 from it. Every other one is
//! PHP's from the start: a stub, a route the target's router can't register, and a translated one
//! whose code may stop at some value ([`crate::late::anywhere`]) after it did something that can't
//! be taken back ([`crate::effects`]). Where it did nothing yet, PHP answers the request that
//! stopped, from the start and once: the app watches what its code does (`target/marks.rs`).
//!
//! The input is the one thing only the request tells. The app looks at it before any of its code
//! runs, and a request whose input that code would stop at goes to PHP as it came ([`asks`]).
//!
//! The owners are the connector's ([`crate::connector::table`]), so the app in front of PHP and
//! the connector in front of both give a request to the same side. The target writes the list into
//! the app, which looks at it before its own router runs (`cognate::FrontRoutes`, the Go target's
//! `go/front`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::body::S;
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::connector::{self, PHP, Table};
use crate::facts::{Facts, PhpRoute, load_routes};
use crate::ir::{App, FrontRoute, RouteTarget, SessionWriter};
use crate::report::{self, Bridge, Bridged, Kind, NeedsPhp, Report, RouteWhy, Status};
use crate::schema::DbSchema;
use crate::{
    Analysis, Error, Generated, Options, Result, Untranslated, asks, blade, effects, flash, guards,
    late, route_order,
};

/// What the rule needs to know of a target.
#[derive(Debug, Clone, Copy)]
pub struct Front {
    /// Its name in the connector's table (`rust`, `go`).
    pub name: &'static str,
    /// Why its HTTP client may answer 501, if it may.
    pub http: Option<&'static str>,
    /// It reads the body of every request before the route's code runs, but for a disk's upload.
    pub reads_all: bool,
}

/// Why a route may answer 501 in an app that leaves no route to PHP and keeps the session itself.
const INPUT: &str = "it reads the request, and the app leaves no route to PHP and has a session of its own, which PHP doesn't know: input the generated app can't read as PHP does (a value only PHP's validator can judge) answers 501 before the route's code runs; with `--session php` PHP answers it";

/// Why a route depends on the PHP version, when it isn't translated without one.
const PARTLY: &str = "a part of it is translated for this PHP version only";

/// The bridge's own endpoints on the PHP side, which no client of the app may reach.
const BRIDGE: &str = "_cognate-bridge";

/// Generates the app with the routes [`Options::untranslated`] leaves to PHP.
///
/// # Errors
///
/// `analyze`'s, and a route list the connector's table can't be made from.
pub fn settle(
    options: &Options,
    facts: Facts,
    db: DbSchema,
    front: Front,
    analyze: &dyn Fn(&Options, Facts, DbSchema) -> Result<Analysis>,
    render: &dyn Fn(Analysis) -> Generated,
) -> Result<Generated> {
    if options.untranslated == Untranslated::Stub {
        return Ok(render(analyze(options, facts, db)?));
    }
    let routes = load_routes(&options.php_facts)?;
    let schema = db.clone();
    let mut analysis = analyze(options, facts, db)?;
    let keyed = keyed(&routes);
    if routes.iter().any(|r| r.order.is_none()) {
        analysis.report.warnings.push(
            "the php-facts don't have the router's order, so no route is left to PHP and what isn't translated answers 501: run php-facts again".to_owned(),
        );
        return Ok(render(analysis));
    }
    check_at_start(&mut analysis);
    let load = || {
        Facts::load(
            &options.app_dir,
            &options.php_facts,
            options.audit.as_deref(),
        )
    };
    // The routes PHP has when the PHP version isn't told: the others don't depend on it.
    let of_version = |options: &Options| -> Result<BTreeMap<String, Vec<String>>> {
        if options.php.is_none() {
            return Ok(BTreeMap::new());
        }
        let mut any = options.clone();
        any.php = None;
        let mut analysis = analyze(&any, load()?, schema.clone())?;
        check_at_start(&mut analysis);
        // One that would stop there goes on as one version does once that is told.
        let plan = Plan::of(&routes, &analysis, front, None, render)?;
        let mut found: BTreeMap<String, Vec<String>> = plan
            .routes
            .into_iter()
            .filter(|r| r.php)
            .map(|r| (r.id, vec![PARTLY.to_owned()]))
            .collect();
        for r in plan.summary.translated {
            found.insert(r.route, r.why);
        }
        Ok(found)
    };
    let mut plan = Plan::of(
        &routes,
        &analysis,
        front,
        Some(&of_version(options)?),
        render,
    )?;
    if plan.splits_session {
        // Both sides answer pages of one visitor: the app keeps PHP's session.
        let mut shared = options.clone();
        shared.php_session = true;
        analysis = analyze(&shared, load()?, schema.clone())?;
        check_at_start(&mut analysis);
        plan = Plan::of(
            &routes,
            &analysis,
            front,
            Some(&of_version(&shared)?),
            render,
        )?;
    }
    if plan.routes.iter().any(|r| r.php || r.looked_at) {
        analysis.app.bridge.routes.clone_from(&plan.routes);
        analysis.app.bridge.asks = std::mem::take(&mut plan.asks);
        hold_sessions(&mut analysis.app);
    }
    let bridge = analysis.app.bridge.clone();
    let mut generated = render(analysis);
    plan.note(&mut generated.report);
    generated.report.warnings.extend(keyed);
    generated.report.needs_php = NeedsPhp::of(&bridge, &generated.report.units);
    Ok(generated)
}

/// What a converted view calls that may stop: at a text with wide characters, a number past the
/// integers, a date in another language, a font manifest, a value of a route's or a comparison's it
/// doesn't follow. A view that only prints stops at a list alone, which PHP can't print either.
const VIEW_STOPS: [&str; 9] = [
    "php_limit(",
    "php_arith(",
    "php_diff_for_humans(",
    "php_date(",
    "php_fonts(",
    "|php_js",
    "php_route(",
    "php_compare(",
    "php_enum(",
];

/// The routes of a page whose view, or one it uses, may stop ([`VIEW_STOPS`]).
fn stopping_views(app: &App) -> BTreeSet<String> {
    let templates: BTreeMap<&str, &str> = app
        .views
        .iter()
        .filter_map(|(path, t)| Some((path.strip_prefix("resources/views/")?, t.as_str())))
        .collect();
    let mut found: BTreeSet<&str> = templates
        .iter()
        .filter(|(_, t)| VIEW_STOPS.iter().any(|call| t.contains(call)))
        .map(|(file, _)| *file)
        .collect();
    loop {
        let users: Vec<&str> = templates
            .iter()
            .filter(|(file, t)| {
                !found.contains(*file) && found.iter().any(|f| t.contains(&format!("\"{f}\"")))
            })
            .map(|(file, _)| *file)
            .collect();
        if users.is_empty() {
            break;
        }
        found.extend(users);
    }
    let mut out = BTreeSet::new();
    if found.is_empty() {
        return out;
    }
    late::visit_routes(app, |id, module, function, _, _| {
        let Some((_, t)) = late::translated_handler(app, module, function) else {
            return;
        };
        let (mut stops, mut open, mut calls) = (false, BTreeSet::new(), Vec::new());
        let mut look = |stmts: &[S], calls: &mut Vec<String>| {
            each_call_in_stmts(stmts, &mut |v| match v {
                Visit::View(name) => {
                    stops |= found.contains(blade::view_file(name).as_str());
                }
                Visit::ViewComputed { views, .. } => {
                    stops |= views
                        .iter()
                        .any(|v| found.contains(blade::view_file(v).as_str()));
                }
                Visit::Call { function, .. } => calls.push(function.to_owned()),
                _ => {}
            });
        };
        look(&t.stmts, &mut calls);
        while let Some(name) = calls.pop() {
            if open.insert(name.clone())
                && let Some(f) = app.app_fns.iter().find(|f| f.rust == name)
                && let Ok(body) = &f.body
            {
                look(body, &mut calls);
            }
        }
        if stops {
            out.insert(id);
        }
    });
    out
}

/// A `web` page whose code may stop holds PHP's session where it has something the save would take from
/// PHP, which may answer the request instead: a flash, the page before this one. One whose middleware
/// writes the session holds it as a page that writes it does.
fn hold_sessions(app: &mut App) {
    let held = |app: &App| {
        let mut writers = app.session_writers.clone();
        let mut stopping = Vec::new();
        late::visit_routes(app, |id, _, _, r, _| {
            let stops = app.bridge.routes.iter().any(|f| f.stops && f.id == id);
            let web = app.routes.web.iter().any(|w| std::ptr::eq(w, r));
            if !stops || !web || !r.methods.iter().any(|m| m == "GET") {
                return;
            }
            let bare = match &r.target {
                RouteTarget::Handler { .. } => None,
                RouteTarget::Dispatch { function } => app
                    .dispatchers
                    .iter()
                    .find(|d| &d.function == function)
                    .and_then(|d| d.bare_uri.clone()),
            };
            let writes = late::translated_middleware(app, r).any(|m| {
                flash::leaves_session(&app.app_fns, m.body.as_deref().unwrap_or_default())
            });
            for uri in std::iter::once(r.uri.clone()).chain(bare) {
                let page = SessionWriter {
                    methods: r.methods.clone(),
                    uri,
                    domain: r.domain.clone(),
                };
                if writers.contains(&page) {
                    continue;
                }
                if writes {
                    writers.push(page);
                } else if !stopping.contains(&page) {
                    stopping.push(page);
                }
            }
        });
        stopping.retain(|page| !writers.contains(page));
        (writers, stopping)
    };
    let (writers, stopping) = held(&app.in_php_order());
    app.rust_order.session_writers = writers;
    app.rust_order.session_stops = stopping;
    let (writers, stopping) = held(app);
    app.session_writers = writers;
    app.session_stops = stopping;
}

/// What only the environment decides, the same for every request: the app checks it once when it
/// starts, and doesn't start without it.
fn check_at_start(analysis: &mut Analysis) {
    let settings = late::connection_settings(&analysis.app);
    analysis.app.bridge.start_connections = settings.into_iter().collect();
}

/// What the report says of the routes whose path only the running PHP app knows.
fn keyed(routes: &[PhpRoute]) -> Vec<String> {
    let ids: Vec<String> = routes
        .iter()
        .filter(|r| r.uri.contains(connector::APP_KEY))
        .map(|r| {
            format!(
                "`{}`",
                connector::route_id(&r.methods, r.domain.as_deref(), &r.uri)
            )
        })
        .collect();
    if ids.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "a part of these paths is another in every app, and Cognate doesn't know how it is computed, so any value is taken there and PHP's router decides: {}",
        ids.join(", ")
    )]
}

/// Who answers each route.
struct Plan {
    /// Every route of the PHP app, in its router's order.
    routes: Vec<FrontRoute>,
    /// Why PHP answers a route, by the route's unit.
    whys: BTreeMap<String, String>,
    summary: report::PhpRoutes,
    /// What the code of the routes looked at asks of the input.
    asks: BTreeMap<String, asks::Asks>,
    /// The app has a session of its own, and PHP answers some of the routes with one.
    splits_session: bool,
}

/// The routes outside the `web` group whose code logs in or out, by `connector::route_id`: it has
/// no remember cookie there.
fn logins_elsewhere(app: &App) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    late::visit_routes(app, |id, module, function, r, _| {
        let web = app.routes.web.iter().any(|w| std::ptr::eq(w, r));
        if let Some((h, t)) = late::translated_handler(app, module, function)
            && !web
            && crate::body::login::changes_login(&t.stmts)
        {
            let source = h.source.as_deref().unwrap_or(&h.php);
            let why = format!("{source}: a login or a logout outside the `web` group");
            out.insert(id, why);
        }
    });
    out
}

/// The connector's table for these routes.
fn table(routes: &[PhpRoute], report: &Value, target: &str) -> Result<Table> {
    connector::table(&connector::Inputs {
        routes,
        apps: &[connector::App {
            name: target,
            report,
            forward: &[],
            policy: None,
        }],
        placement: None,
    })
}

impl Plan {
    /// `of_version`: the routes that are PHP's when its version isn't told; `None` asks for those,
    /// so that every route whose code may stop is.
    fn of(
        routes: &[PhpRoute],
        analysis: &Analysis,
        front: Front,
        of_version: Option<&BTreeMap<String, Vec<String>>>,
        render: &dyn Fn(Analysis) -> Generated,
    ) -> Result<Plan> {
        let report = render(analysis.clone()).report;
        let mut ordered: Vec<&PhpRoute> = routes.iter().collect();
        ordered.sort_by_key(|r| r.order);

        // The routes whose code may answer 501 to some request, by unit.
        let stops = late::anywhere(&analysis.app, front.http);
        let asked = asks::of(&analysis.app);
        let logins = logins_elsewhere(&analysis.app);
        let own_session = report.session == Some("own");
        let hidden = |r: &PhpRoute| r.uri.split('/').next() == Some(BRIDGE);
        let raw = serde_json::to_value(&report)
            .map_err(|e| Error::new(format!("can't read the report: {e}")))?;
        // PHP can answer a request that stopped: it did nothing before, and PHP knows its session.
        let done = effects::stops(&analysis.app, front.http);
        let with_session: BTreeSet<String> = if own_session {
            let table = table(routes, &raw, front.name)?;
            let session = table.routes.into_iter().filter(|r| r.session);
            session.map(|r| r.id).collect()
        } else {
            BTreeSet::new()
        };
        let known = of_version.is_some();
        let hands_over = |id: &str| known && !done.contains_key(id) && !with_session.contains(id);
        // What stops a route with a session of the app's own at a value of the app's: nobody answers.
        let unanswered = if own_session {
            crate::open_stops::anywhere(&analysis.app)
        } else {
            BTreeMap::new()
        };
        let of_version = of_version.cloned().unwrap_or_default();
        let mut handed: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut stopping: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for r in &ordered {
            let id = connector::route_id(&r.methods, r.domain.as_deref(), &r.uri);
            if let Some(whys) = stops.get(&id)
                && hands_over(&id)
                // What stops it once PHP can't start over is why it is PHP's.
                let whys = done.get(&id).filter(|_| known).unwrap_or(whys);
                && !hidden(r)
            {
                handed.insert(id.clone(), whys.clone());
            } else if let Some(whys) = stops.get(&id) {
                stopping
                    .entry(format!("route:{}", r.label()))
                    .or_default()
                    .extend(whys.iter().cloned());
            } else if let Some(whys) = done.get(&id).filter(|_| known) {
                // Only what it did before leaves its stop without an answer: a view after a request
                // it sent, say.
                stopping
                    .entry(format!("route:{}", r.label()))
                    .or_default()
                    .extend(whys.iter().cloned());
            }
            if let Some(why) = logins.get(&id) {
                let known = stopping.entry(format!("route:{}", r.label()));
                known.or_default().push(why.clone());
            }
            if let Some(Err(why)) = asked.get(&id) {
                let known = stopping.entry(format!("route:{}", r.label()));
                known.or_default().push(format!("it reads {why}"));
            }
        }
        // What the look at the request settles doesn't stop after a write either.
        let settled = |unit: &str, why: &str| {
            let Some((_, why)) = why.split_once(": ") else {
                return false;
            };
            let mut ids = ordered
                .iter()
                .filter(|r| format!("route:{}", r.label()) == unit)
                .map(|r| connector::route_id(&r.methods, r.domain.as_deref(), &r.uri))
                .peekable();
            ids.peek().is_some()
                && ids.all(|id| {
                    let left = stops.get(&id).is_some_and(|whys| {
                        whys.iter()
                            .any(|w| w.split_once(": ").is_some_and(|(_, w)| w == why))
                    });
                    !left && matches!(asked.get(&id), Some(Ok(asks)) if asks.settled.contains(why))
                })
        };
        let all_handed = |unit: &str| {
            let mut ids = ordered
                .iter()
                .filter(|r| format!("route:{}", r.label()) == unit)
                .map(|r| connector::route_id(&r.methods, r.domain.as_deref(), &r.uri))
                .peekable();
            ids.peek().is_some() && ids.all(|id| hands_over(&id))
        };
        for u in report.units.iter().filter(|u| u.kind == Kind::Route) {
            for key in [late::DETAIL, guards::DETAIL] {
                let whys = u.details.get(key).and_then(Value::as_array);
                for why in whys.into_iter().flatten().filter_map(Value::as_str) {
                    if key == late::DETAIL && (settled(&u.id, why) || all_handed(&u.id)) {
                        continue;
                    }
                    let known = stopping.entry(u.id.clone()).or_default();
                    if !known.iter().any(|k| k == why) {
                        known.push(why.to_owned());
                    }
                }
            }
        }
        let mut ruled = raw;
        for u in ruled["units"].as_array_mut().into_iter().flatten() {
            let stops = u["id"].as_str().is_some_and(|id| stopping.contains_key(id));
            if stops && u["status"] == json!("generated") {
                u["status"] = json!("partial");
            }
        }

        let mut splits_session = false;
        if own_session {
            let mut joint = ruled.clone();
            joint["session"] = json!("php");
            let owners = table(routes, &joint, front.name)?.routes;
            let one = |php: bool| owners.iter().any(|r| r.session && (r.owner == PHP) == php);
            splits_session = one(true) && one(false);
        }
        let table = table(routes, &ruled, front.name)?;

        let units: BTreeMap<&str, &report::Unit> =
            report.units.iter().map(|u| (u.id.as_str(), u)).collect();
        let inputs = late::reads_input(&analysis.app);
        let raw = late::takes_raw_body(&analysis.app);
        let may_stop: Vec<bool> = ordered
            .iter()
            .zip(&table.routes)
            .map(|(r, t)| t.owner != PHP && !hidden(r) && handed.contains_key(&t.id))
            .collect();
        let views = stopping_views(&analysis.app);
        let shapes: Vec<route_order::Facts> =
            ordered.iter().map(|r| route_order::Facts::of(r)).collect();
        // A package's prefix forwards these already (`BridgeWiring::forward`).
        let by_prefix = |label: &str| {
            units.get(label).is_some_and(|u| {
                u.status == Status::Forwarded
                    && u.details.get("body").and_then(Value::as_str) == Some("forwarded")
            })
        };
        let php: Vec<bool> = ordered
            .iter()
            .zip(&table.routes)
            .map(|(r, t)| {
                t.owner == PHP && !hidden(r) && !by_prefix(&format!("route:{}", r.label()))
            })
            .collect();
        // The code of these is PHP's of one version, which PHP has yet to say it runs.
        let versioned: Vec<bool> = ordered
            .iter()
            .zip(&table.routes)
            .zip(&php)
            .map(|((r, t), php)| {
                !php && t.owner != PHP && !hidden(r) && of_version.contains_key(&t.id)
            })
            .collect();
        let some_php = php.contains(&true) || versioned.contains(&true);
        let reads: Vec<bool> = ordered
            .iter()
            .zip(&table.routes)
            .map(|(r, t)| {
                let probed = matches!(asked.get(&t.id), Some(Ok(a)) if !a.probes.is_empty());
                let reads =
                    (front.reads_all && !raw.contains(&t.id)) || inputs.contains(&t.id) || probed;
                reads && t.owner != PHP && !hidden(r)
            })
            .collect();
        // PHP can answer for a visitor only where it knows the session. An app that leaves it no
        // route isn't made to need it for the session's sake.
        let mut looked_at: Vec<bool> = reads
            .iter()
            .zip(&table.routes)
            .zip(versioned.iter().zip(&may_stop))
            .map(|((reads, t), (versioned, stops))| {
                // A date it can't hold stops it before its first effect, not after.
                let far = !t.session && analysis.app.bridge.dates_untaken.contains(&t.id);
                let far = far && t.owner != PHP;
                *versioned || *stops || far || *reads && (some_php || !own_session || !t.session)
            })
            .collect();
        let behind = some_php || looked_at.contains(&true);
        // With PHP behind the app anyway, it keeps every request until its code is through: a stop
        // that nothing above foresaw is PHP's to answer too.
        if behind {
            for (looked_at, (r, t)) in looked_at.iter_mut().zip(ordered.iter().zip(&table.routes)) {
                *looked_at |=
                    t.owner != PHP && !hidden(r) && !raw.contains(&t.id) && hands_over(&t.id);
            }
        }
        splits_session |= own_session
            && looked_at
                .iter()
                .zip(&table.routes)
                .any(|(l, t)| *l && t.session);

        let mut plan = Plan {
            routes: Vec::new(),
            whys: BTreeMap::new(),
            summary: report::PhpRoutes {
                version: analysis.app.bridge.php.clone(),
                ..report::PhpRoutes::default()
            },
            asks: BTreeMap::new(),
            splits_session,
        };
        for (i, (r, t)) in ordered.iter().zip(&table.routes).enumerate() {
            let unit = format!("route:{}", r.label());
            let status = units.get(unit.as_str()).map(|u| u.status);
            let known = stopping.get(&unit).cloned().unwrap_or_default();
            // PHP's list has it too where only PHP's router can tell the two apart. Not one with
            // a session of the app's own: PHP has another for the visitor.
            let shared = !php[i]
                && !hidden(r)
                && !(own_session && t.session)
                && behind
                && shapes.iter().enumerate().any(|(j, other)| {
                    (php[j] || looked_at[j])
                        && (i == j || route_order::share_a_path(&shapes[i], other))
                });
            if php[i] {
                let mut why = t.why.clone();
                if status == Some(Status::Generated) {
                    if !known.is_empty() {
                        why = known;
                    }
                    plan.summary.translated.push(RouteWhy {
                        route: t.id.clone(),
                        why: why.clone(),
                    });
                }
                plan.summary.routes += 1;
                plan.whys.insert(unit, why.join("; "));
            } else if looked_at[i] {
                plan.summary.looked_at.push(t.id.clone());
                if versioned[i] {
                    plan.summary.of_version.push(RouteWhy {
                        route: t.id.clone(),
                        why: of_version[&t.id].clone(),
                    });
                }
                if may_stop[i] {
                    plan.summary.may_stop.push(RouteWhy {
                        route: t.id.clone(),
                        why: handed[&t.id].clone(),
                    });
                }
                if let Some(Ok(asks)) = asked.get(&t.id) {
                    plan.asks.insert(t.id.clone(), asks.clone());
                }
            } else if t.owner != PHP && !hidden(r) {
                let mut why = Vec::new();
                if reads[i] {
                    why.push(INPUT.to_owned());
                }
                if t.session {
                    why.extend(unanswered.get(&t.id).into_iter().flatten().cloned());
                }
                if !why.is_empty() {
                    let route = t.id.clone();
                    plan.summary.may_answer_501.push(RouteWhy { route, why });
                }
            }
            if shared {
                plan.summary.listed_too.push(t.id.clone());
            }
            plan.routes.push(FrontRoute {
                id: t.id.clone(),
                methods: t.methods.clone(),
                scheme: t.scheme.clone(),
                regex: t.regex.clone(),
                host_regex: t.host_regex.clone(),
                approx: t.approx,
                php: php[i],
                shared,
                looked_at: looked_at[i],
                stops: may_stop[i] || (looked_at[i] && views.contains(&t.id)),
                of_version: versioned[i],
            });
        }
        Ok(plan)
    }

    /// Says in the report who answers what.
    fn note(self, report: &mut Report) {
        for unit in report.units.iter_mut().filter(|u| u.kind == Kind::Route) {
            let Some(why) = self.whys.get(&unit.id) else {
                continue;
            };
            unit.status = Status::Forwarded;
            unit.details.insert("body".to_owned(), json!("forwarded"));
            // Of the code that runs only without PHP.
            unit.details.remove(late::DETAIL);
            unit.details.remove(guards::DETAIL);
            unit.reasons.insert(0, format!("PHP answers it: {why}"));
            unit.bridged.push(Bridged {
                strategy: Bridge::HttpForward,
                construct: "the whole route".to_owned(),
                location: unit.source.clone(),
                how: "The generated app forwards the request to PHP before its own router runs."
                    .to_owned(),
            });
        }
        report.routes.php = Some(self.summary);
        report.finish();
    }
}

/// The rule's lines in the summary the command prints.
pub(crate) fn summary(routes: &report::PhpRoutes) -> String {
    let mut lines = String::new();
    let _ = writeln!(
        lines,
        "left to PHP: {} routes, {} of them translated",
        routes.routes,
        routes.translated.len()
    );
    for r in &routes.translated {
        let _ = writeln!(lines, "  {}: {}", r.route, r.why.join("; "));
    }
    let untold = |r: &&RouteWhy| r.why.iter().all(|w| w.contains(crate::php_range::TOLD));
    let untold = routes.translated.iter().filter(untold).count();
    if untold > 0 {
        let _ = writeln!(
            lines,
            "PHP's only because its version isn't told: {untold} of them; add `--php=` and the version the app runs"
        );
    }
    let _ = writeln!(
        lines,
        "answered here, but for the requests only PHP can answer: {} routes",
        routes.looked_at.len()
    );
    let _ = writeln!(
        lines,
        "with code known to stop at some value, where PHP answers instead: {} of them",
        routes.may_stop.len()
    );
    if let Some(version) = &routes.version {
        let _ = writeln!(
            lines,
            "answered here once PHP says it runs PHP {version}: {} of them",
            routes.of_version.len()
        );
    }
    // The report has the reasons with each route.
    let with = |stored: bool| {
        let has = |r: &&RouteWhy| r.why.iter().any(|w| (w != INPUT) == stored);
        routes.may_answer_501.iter().filter(has).count()
    };
    let why = if routes.may_answer_501.is_empty() {
        String::new()
    } else {
        format!(
            " ({} at input only PHP can judge, {} at a stored value, an answer or an error only PHP handles): the app has a session of its own, which PHP doesn't know; `--session php` shares PHP's",
            with(false),
            with(true)
        )
    };
    let _ = writeln!(
        lines,
        "may still answer 501 with PHP connected: {} routes{why}",
        routes.may_answer_501.len()
    );
    lines
}

/// The routes PHP's list has (`cognate-bridge.forward.routes`): the ones left to PHP, then the
/// app's own PHP gets requests of, or that share a path with one.
pub fn listed(routes: &[FrontRoute]) -> (Vec<&str>, Vec<&str>) {
    let ids = |wanted: &dyn Fn(&FrontRoute) -> bool| {
        let ids: BTreeSet<&str> = routes
            .iter()
            .filter(|r| wanted(r))
            .map(|r| r.id.as_str())
            .collect();
        ids.into_iter().collect::<Vec<_>>()
    };
    (ids(&|r| r.php), ids(&|r| r.shared && !r.php))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_says_in_one_line_what_may_still_answer_501() {
        let mut routes = report::PhpRoutes::default();
        let last = |routes: &report::PhpRoutes| {
            let lines = summary(routes);
            lines.lines().last().unwrap_or_default().to_owned()
        };
        assert_eq!(
            last(&routes),
            "may still answer 501 with PHP connected: 0 routes"
        );
        let stored = "NoteController.php: a stored far date".to_owned();
        routes.may_answer_501 = [vec![INPUT.to_owned(), stored.clone()], vec![stored]]
            .map(|why| RouteWhy {
                route: "POST notes".to_owned(),
                why,
            })
            .into();
        let line = last(&routes);
        assert!(line.contains(": 2 routes (1 at input"), "{line}");
        assert!(line.contains(", 2 at a stored value"), "{line}");
        assert!(line.contains("a session of its own"), "{line}");
        assert!(line.contains("`--session php`"), "{line}");
    }
}
