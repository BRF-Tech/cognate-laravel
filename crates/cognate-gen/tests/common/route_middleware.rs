//! A middleware the route doesn't name (its group's, a global one, what an alias stands for here)
//! is applied as PHP does or the route answers 501, never left out. Both targets' tests check each
//! case on a copy of tx-app, whose routes are all in the `api` group.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::{Kind, Status, Unit};
use serde_json::{Value, json};

/// The route the single-route cases change; both targets generate it in full otherwise.
pub const ROUTE: &str = "route:GET|HEAD api/orders/queue";
/// An app middleware both targets translate, copied from bridge-app: 403 without the role.
const ROLE: &str = "App\\Http\\Middleware\\EnsureRole";
/// One of a package.
const GATE: &str = "Acme\\Gate\\CheckBadge";
/// An app middleware that reads the request's input, written into the copy.
const READS_INPUT: &str = "App\\Http\\Middleware\\ReadsInput";
const READS_INPUT_PHP: &str = r#"<?php

namespace App\Http\Middleware;

use Closure;
use Illuminate\Http\Request;

class ReadsInput
{
    public function handle(Request $request, Closure $next)
    {
        if ($request->input('key') !== 'abc') {
            abort(403);
        }

        return $next($request);
    }
}
"#;
/// What sentry-laravel adds to the kernel when a DSN is set.
const SENTRY: &[&str] = &[
    "Sentry\\Laravel\\Tracing\\Middleware",
    "Sentry\\Laravel\\Http\\SetRequestMiddleware",
    "Sentry\\Laravel\\Http\\SetRequestIpMiddleware",
    "Sentry\\Laravel\\Http\\FlushEventsMiddleware",
];
const TRIM: &str = "Illuminate\\Foundation\\Http\\Middleware\\TrimStrings";

pub enum Then {
    /// Answers 501, and the report names this.
    Refused(&'static str),
    /// Runs `EnsureRole` with these parameters, in this order.
    Applied(&'static [&'static str]),
}

pub struct Case {
    pub what: &'static str,
    /// Changes the facts: `laravel.http_middleware`, then `ROUTE`'s entry.
    pub change: fn(&mut Value, &mut Value),
    /// Every route, not only `ROUTE`.
    pub all: bool,
    pub then: Then,
}

pub const CASES: &[Case] = &[
    Case {
        what: "a package's middleware in the group",
        change: |http, _| push(&mut http["groups"]["api"], GATE),
        all: true,
        then: Then::Refused(GATE),
    },
    Case {
        what: "an app middleware in the group",
        change: |http, _| push(&mut http["groups"]["api"], &format!("{ROLE}:manager")),
        all: true,
        then: Then::Applied(&["manager"]),
    },
    Case {
        what: "an alias in the group",
        change: |http, _| push(&mut http["groups"]["api"], "auth.session"),
        all: true,
        then: Then::Refused("Illuminate\\Session\\Middleware\\AuthenticateSession"),
    },
    Case {
        what: "a group in the group",
        change: |http, _| {
            http["groups"]["staff"] = json!([GATE]);
            push(&mut http["groups"]["api"], "staff");
        },
        all: true,
        then: Then::Refused(GATE),
    },
    Case {
        what: "a package's global middleware",
        change: |http, _| push(&mut http["global"], GATE),
        all: true,
        then: Then::Refused(GATE),
    },
    Case {
        what: "a global app middleware with a parameter",
        change: |http, _| push(&mut http["global"], &format!("{ROLE}:manager")),
        all: true,
        then: Then::Applied(&["manager"]),
    },
    Case {
        what: "a global app middleware before the input is trimmed",
        change: |http, _| {
            let global = http["global"].as_array_mut().unwrap();
            global.insert(0, READS_INPUT.into());
        },
        all: true,
        then: Then::Refused("ReadsInput before TrimStrings"),
    },
    Case {
        what: "Sentry's global middleware",
        change: |http, _| {
            for m in SENTRY {
                push(&mut http["global"], m);
            }
        },
        all: true,
        then: Then::Applied(&[]),
    },
    Case {
        what: "another middleware of Sentry's",
        change: |http, _| push(&mut http["global"], "Sentry\\Laravel\\Http\\Other"),
        all: true,
        then: Then::Refused("Sentry\\Laravel\\Http\\Other"),
    },
    Case {
        what: "an alias of an app middleware, with a parameter",
        change: |http, route| {
            http["aliases"]["role"] = ROLE.into();
            push(&mut route["middleware"], "role:manager");
            push(
                &mut route["middleware_expanded"],
                &format!("{ROLE}:manager"),
            );
        },
        all: false,
        then: Then::Applied(&["manager"]),
    },
    Case {
        what: "an alias that stands for another class",
        change: |http, route| {
            http["aliases"]["can"] = GATE.into();
            push(&mut route["middleware"], "can:view");
            push(&mut route["middleware_expanded"], &format!("{GATE}:view"));
        },
        all: false,
        then: Then::Refused("Acme\\Gate\\CheckBadge:view"),
    },
    Case {
        what: "a default global middleware taken out",
        change: |http, _| {
            let global = http["global"].as_array_mut().unwrap();
            global.retain(|m| m != TRIM);
        },
        all: true,
        then: Then::Refused("no global TrimStrings"),
    },
    Case {
        what: "a middleware the route names and leaves out by its class",
        change: |http, route| {
            http["aliases"]["gate"] = GATE.into();
            push(&mut route["middleware"], "gate");
            route["excluded_middleware"] = json!([GATE]);
        },
        all: false,
        then: Then::Applied(&[]),
    },
    Case {
        what: "the order the router sorts the route's middleware in",
        change: |_, route| {
            for role in ["manager", "editor"] {
                push(&mut route["middleware"], &format!("{ROLE}:{role}"));
            }
            for role in ["editor", "manager"] {
                push(&mut route["middleware_expanded"], &format!("{ROLE}:{role}"));
            }
        },
        all: false,
        then: Then::Applied(&["editor", "manager"]),
    },
    Case {
        what: "facts that don't record the middleware's settings",
        change: |http, _| http["settings"] = Value::Null,
        all: true,
        then: Then::Refused("unknown HTTP middleware settings"),
    },
    Case {
        what: "CORS settings no file of the app holds",
        change: |http, _| http["settings"]["cors"]["config"]["max_age"] = json!(60),
        all: true,
        then: Then::Refused("CORS settings"),
    },
    Case {
        what: "trusted proxies no code of the app names",
        change: |http, _| http["settings"]["proxies"]["at"] = json!("*"),
        all: true,
        then: Then::Refused("trusted proxies"),
    },
    Case {
        what: "input the app decides to trim for each request",
        change: |http, _| http["settings"]["trim"]["skip"] = json!(1),
        all: true,
        then: Then::Refused("input that isn't trimmed"),
    },
    Case {
        what: "facts that don't record the HTTP middleware",
        change: |http, _| *http = Value::Null,
        all: true,
        then: Then::Refused("unknown HTTP middleware"),
    },
];

/// How a target registers `ROUTE`.
pub struct Target {
    /// The generated file with the registration, and what it starts with.
    pub routes: &'static str,
    pub line: &'static str,
    /// A 501 stub in it.
    pub refuses: fn(&str) -> bool,
    /// `EnsureRole` with one parameter in it.
    pub applies: fn(&str) -> String,
}

pub fn push(list: &mut Value, middleware: &str) {
    list.as_array_mut().unwrap().push(middleware.into());
}

impl Case {
    /// tx-app with `EnsureRole`, its facts, and the facts as this case changes them, under `dir`.
    pub fn write(&self, app: &Path, facts: &Path, dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let to = dir.join("app");
        copy(app, &to);
        let role = "app/Http/Middleware/EnsureRole.php";
        std::fs::create_dir_all(to.join("app/Http/Middleware")).unwrap();
        let source = app.join("../../bridge-app/app").join(role);
        std::fs::copy(source, to.join(role)).unwrap();
        std::fs::write(
            to.join("app/Http/Middleware/ReadsInput.php"),
            READS_INPUT_PHP,
        )
        .unwrap();
        let facts = std::fs::read_to_string(facts).unwrap();
        let plain: Value = serde_json::from_str(&facts).unwrap();
        let mut changed = plain.clone();
        let mut http = changed["laravel"]["http_middleware"].take();
        let route = changed["laravel"]["routes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| format!("route:{} {}", text(&r["method"]), text(&r["uri"])) == ROUTE)
            .unwrap();
        (self.change)(&mut http, route);
        let laravel = changed["laravel"].as_object_mut().unwrap();
        laravel.remove("http_middleware");
        if !http.is_null() {
            laravel.insert("http_middleware".to_owned(), http);
        }
        let write = |name: &str, json: &Value| {
            let path = dir.join(name);
            std::fs::write(&path, json.to_string()).unwrap();
            path
        };
        let plain = write("plain.json", &plain);
        (to, plain, write("changed.json", &changed))
    }

    /// Checks what is generated from the changed facts (`got`) against the unchanged (`plain`).
    pub fn check(&self, got: &Generated, plain: &Generated, target: &Target) {
        let what = self.what;
        let (units, before) = (route_units(got), route_units(plain));
        assert!(units.len() > 1 && units.len() == before.len(), "{what}");
        assert_eq!(before[ROUTE].status, Status::Generated, "{what}");
        for (id, unit) in &units {
            let text = serde_json::to_string(unit).unwrap();
            if !self.all && *id != ROUTE {
                let expected = serde_json::to_string(before[id]).unwrap();
                assert_eq!(text, expected, "{what}: another route changed");
                continue;
            }
            match self.then {
                Then::Applied(_) => assert_eq!(unit.status, before[id].status, "{what}: {text}"),
                Then::Refused(name) => {
                    assert_eq!(unit.status, Status::Partial, "{what}: {text}");
                    let named = |r: &String| r.contains("middleware stubbed") && r.contains(name);
                    assert!(unit.reasons.iter().any(named), "{what}: {text}");
                }
            }
        }
        let was = registration(plain, target);
        assert!(!(target.refuses)(was), "{what}: {was}");
        let now = registration(got, target);
        let Then::Applied(roles) = self.then else {
            assert!((target.refuses)(now), "{what}: {now}");
            return;
        };
        assert!(!(target.refuses)(now), "{what}: {now}");
        if roles.is_empty() {
            assert_eq!(now, was, "{what}");
        }
        let mut from = 0;
        for role in roles {
            let applied = (target.applies)(role);
            let at = now[from..].find(&applied);
            from += at.unwrap_or_else(|| panic!("{what}: {applied} in {now}")) + applied.len();
        }
    }
}

/// The report names each of [`SENTRY`] the app runs as skipped.
pub fn skipped_is_named(case: &Case, got: &Generated) {
    if case.what != "Sentry's global middleware" {
        return;
    }
    for m in SENTRY {
        let id = format!("middleware:{m}");
        let unit = got.report.units.iter().find(|u| u.id == id).unwrap();
        assert_eq!(unit.status, Status::KeptInPhp, "{id}");
        assert!(unit.reasons[0].starts_with("skipped: "), "{id}");
    }
}

/// A middleware PHP runs before the `web` group's cookies, session and CSRF check: at the start of
/// the target's `web` group when every `web` route starts with it, else a 501.
pub struct WebFirst<'a> {
    pub generate: &'a dyn Fn(&Path, &Path) -> Generated,
    /// The generated files of the `web` routes and of the group, and what registers `ROUTE`.
    pub routes: &'static str,
    pub group: &'static str,
    pub line: &'static str,
    /// `EnsureRole:manager` at the start of the group.
    pub prepended: &'static str,
}

impl WebFirst<'_> {
    pub fn check(&self, app: &Path, facts: &Path) {
        // `routes`: which of the two `web` routes name it, before the group.
        let run = |group: bool, routes: [bool; 2]| {
            let dir = tempfile::tempdir().unwrap();
            let nothing = Case {
                what: "",
                change: |_, _| (),
                all: true,
                then: Then::Applied(&[]),
            };
            let (app, _, facts) = nothing.write(app, facts, dir.path());
            let mut v: Value =
                serde_json::from_str(&std::fs::read_to_string(&facts).unwrap()).unwrap();
            let own = format!("{ROLE}:manager");
            let laravel = &mut v["laravel"];
            let members = laravel["http_middleware"]["groups"]["web"]
                .as_array_mut()
                .unwrap();
            if group {
                members.insert(0, own.clone().into());
            }
            let members = members.clone();
            let uris = ["api/orders/queue", "api/orders/lookup"];
            for (uri, names) in uris.iter().zip(routes) {
                let all = laravel["routes"].as_array_mut().unwrap();
                let route = all.iter_mut().find(|r| r["uri"] == *uri).unwrap();
                let own: Vec<Value> = names.then(|| own.clone().into()).into_iter().collect();
                route["middleware"] = [&own[..], &["web".into()]].concat().into();
                route["middleware_expanded"] = [&own[..], &members[..]].concat().into();
            }
            std::fs::write(&facts, v.to_string()).unwrap();
            (self.generate)(&app, &facts)
        };
        let file = |g: &Generated, path: &str| {
            let found = g.files.iter().find(|f| f.path == path).unwrap();
            found.contents.clone()
        };
        let line = |g: &Generated| {
            let text = file(g, self.routes);
            let from = text.find(self.line).unwrap();
            text[from..].split("\n\n").next().unwrap().to_owned()
        };
        let plain = run(false, [false, false]);
        assert!(!file(&plain, self.group).contains(self.prepended));
        for (what, got) in [
            ("the group's", run(true, [false, false])),
            ("both routes'", run(false, [true, true])),
        ] {
            assert!(file(&got, self.group).contains(self.prepended), "{what}");
            assert_eq!(line(&got), line(&plain), "{what}");
            let status = |g: &Generated| route_units(g)[ROUTE].status;
            assert_eq!(status(&got), status(&plain), "{what}");
        }
        let one = run(false, [true, false]);
        assert!(!file(&one, self.group).contains(self.prepended));
        let named = |r: &String| r.contains("EnsureRole before the web group");
        assert!(route_units(&one)[ROUTE].reasons.iter().any(named));
    }
}

/// A route that binds a model, which PHP looks up before the middleware sorted after
/// `SubstituteBindings`: a middleware that looks it up runs before those, or the route is a 501.
pub struct BindsFirst<'a> {
    pub generate: &'a dyn Fn(&Path, &Path) -> Generated,
    /// The generated file of the `api` routes and what registers [`BOUND`].
    pub routes: &'static str,
    pub line: &'static str,
    /// The lookup and `EnsureRole:manager` on the route.
    pub bind: &'static str,
    pub role: &'static str,
    /// The generated file with the lookup, and what it has: the key, then the `404`.
    pub file: &'static str,
    pub lookup: [&'static str; 2],
}

const BOUND: &str = "api/orders/{order}/parent";
/// An app middleware that reads the bound parameter, and one that writes, written into the copy.
const BETWEEN: [(&str, &str); 2] = [
    (
        "ReadsOrder",
        "if ($request->route('order') === '7') {\n            abort(403);\n        }",
    ),
    (
        "WritesOrder",
        "\\App\\Models\\Order::query()->update(['reference' => 'x']);",
    ),
];

impl BindsFirst<'_> {
    pub fn check(&self, app: &Path, facts: &Path) {
        let run = |before: &[&str], after: &[&str], constraint: bool| {
            let dir = tempfile::tempdir().unwrap();
            let nothing = Case {
                what: "",
                change: |_, _| (),
                all: true,
                then: Then::Applied(&[]),
            };
            let (app, _, facts) = nothing.write(app, facts, dir.path());
            for (name, body) in BETWEEN {
                let php = READS_INPUT_PHP.replace("ReadsInput", name);
                let (head, rest) = php.split_once("if (").unwrap();
                let (_, tail) = rest.split_once("}\n").unwrap();
                let path = app.join(format!("app/Http/Middleware/{name}.php"));
                std::fs::write(path, format!("{head}{body}\n{tail}")).unwrap();
            }
            let mut v: Value =
                serde_json::from_str(&std::fs::read_to_string(&facts).unwrap()).unwrap();
            let all = v["laravel"]["routes"].as_array_mut().unwrap();
            // It takes the same paths, without the middleware: a 501 for that.
            all.retain(|r| r["uri"] != "api/orders/{number}/{total}");
            let route = all.iter_mut().find(|r| r["uri"] == BOUND).unwrap();
            for m in before.iter().chain(after) {
                push(&mut route["middleware"], m);
            }
            let resolved = route["middleware_expanded"].as_array_mut().unwrap();
            for (i, m) in before.iter().enumerate() {
                resolved.insert(i, (*m).into());
            }
            resolved.extend(after.iter().map(|m| (*m).into()));
            if constraint {
                route["wheres"] = json!({"order": "[0-9]+"});
            }
            std::fs::write(&facts, v.to_string()).unwrap();
            (self.generate)(&app, &facts)
        };
        let id = format!("route:GET|HEAD {BOUND}");
        let line = |g: &Generated| {
            let file = g.files.iter().find(|f| f.path == self.routes).unwrap();
            let text = &file.contents;
            let from = text.find(self.line).unwrap();
            text[from..].split("// ").next().unwrap().to_owned()
        };
        let role = format!("{ROLE}:manager");
        let plain = run(&[], &[], false);
        assert_eq!(route_units(&plain)[id.as_str()].status, Status::Generated);
        assert!(!line(&plain).contains(self.bind));
        let first = line(&run(&[&role], &[], false));
        assert!(
            first.contains(self.role) && !first.contains(self.bind),
            "{first}"
        );

        let got = run(&[], &[&role], false);
        assert_eq!(route_units(&got)[id.as_str()].status, Status::Generated);
        let now = line(&got);
        let (bind, then) = (now.find(self.bind), now.find(self.role));
        assert!(bind.is_some() && bind < then, "{now}");
        let file = got.files.iter().find(|f| f.path == self.file).unwrap();
        let [key, missing] = self.lookup.map(|part| file.contents.find(part));
        assert!(key.is_some() && key < missing, "{}", file.contents);

        for (after, constraint, why) in [
            (
                "App\\Http\\Middleware\\ReadsOrder",
                false,
                "reads the bound route parameter",
            ),
            ("App\\Http\\Middleware\\WritesOrder", false, "may write"),
            (role.as_str(), true, "constraint"),
        ] {
            let got = run(&[], &[after], constraint);
            let units = route_units(&got);
            let unit = units[id.as_str()];
            assert_eq!(unit.status, Status::Partial, "{after}");
            let named = |r: &String| r.contains("SubstituteBindings of");
            assert!(
                unit.reasons.iter().any(named),
                "{after}: {:?}",
                unit.reasons
            );
            let stub = format!("middleware:SubstituteBindings of GET|HEAD {BOUND}");
            let stub = got.report.units.iter().find(|u| u.id == stub).unwrap();
            assert!(stub.gaps[0].evidence.contains(why), "{:?}", stub.gaps);
        }
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

pub fn route_units(g: &Generated) -> BTreeMap<&str, &Unit> {
    g.report
        .units
        .iter()
        .filter(|u| u.kind == Kind::Route)
        .map(|u| (u.id.as_str(), u))
        .collect()
}

/// A session may still identify the user after a password change. Until AuthenticateSession
/// is implemented, both session modes must stop before serving even a public page.
pub fn authenticate_session(
    options: fn(&str) -> cognate_gen::Options,
    generate: impl Fn(&cognate_gen::Options) -> Generated,
    routes: &str,
    refusal: &str,
) {
    for (fixture, mode, page, other) in [
        ("bridge-app", "php", "notes/list", "notes/new"),
        ("errors-app", "own", "boom", "/"),
    ] {
        let mut opts = options(fixture);
        let original = std::fs::read_to_string(&opts.php_facts).unwrap();
        let dir = tempfile::tempdir().unwrap();
        opts.php_facts = dir.path().join("php-facts.json");
        for group in [false, true] {
            let mut facts: Value = serde_json::from_str(&original).unwrap();
            let app = &mut facts["laravel"];
            let class = "Illuminate\\Session\\Middleware\\AuthenticateSession";
            if group {
                push(&mut app["http_middleware"]["groups"]["web"], class);
            }
            for route in app["routes"].as_array_mut().unwrap() {
                if group
                    && route["middleware"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|m| m == "web")
                {
                    push(&mut route["middleware_expanded"], class);
                } else if !group && route["uri"] == page {
                    push(&mut route["middleware"], "auth.session");
                    push(&mut route["middleware_expanded"], class);
                }
            }
            std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
            let got = generate(&opts);
            assert_eq!(got.report.session, Some(mode));
            let units = route_units(&got);
            for uri in [page, other] {
                let id = format!("route:GET|HEAD {uri}");
                let unit = units[id.as_str()];
                if group || uri == page {
                    assert_eq!(unit.status, Status::Partial, "{id}");
                    assert!(
                        unit.reasons.iter().any(|reason| {
                            reason.contains("middleware stubbed")
                                && (reason.contains(class) || reason.contains("auth.session"))
                        }),
                        "{id}: {:?}",
                        unit.reasons
                    );
                } else {
                    assert_eq!(unit.status, Status::Generated, "{id}");
                }
            }
            let file = got.files.iter().find(|f| f.path == routes).unwrap();
            let path = format!("(\"/{page}\",");
            let (_, rest) = file.contents.split_once(&path).unwrap();
            let line = rest.split_once("\n\t//").map_or(rest, |(line, _)| line);
            let line = line.split(';').next().unwrap();
            assert!(line.contains(refusal), "{page}: {line}");
        }
    }
}

/// The statement that registers `ROUTE`.
fn registration<'a>(g: &'a Generated, target: &Target) -> &'a str {
    let file = g.files.iter().find(|f| f.path == target.routes).unwrap();
    let from = file.contents.find(target.line).unwrap();
    let rest = &file.contents[from..];
    let end = rest
        .find("\n\t//")
        .or_else(|| rest.find(';'))
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Give each action two registrations. Only one writes in middleware.
pub fn translation_keys(o: &mut cognate_gen::Options, dir: &Path) {
    let app = dir.join("app");
    copy(&o.app_dir, &app);
    o.app_dir = app.clone();
    let http = app.join("app/Http");
    std::fs::create_dir_all(http.join("Middleware")).unwrap();
    std::fs::write(
        http.join("Middleware/RecordVisit.php"),
        r#"<?php
namespace App\Http\Middleware;
use App\Models\Skein;
use Closure;
use Illuminate\Http\Request;

class RecordVisit
{
    public function handle(Request $request, Closure $next): mixed
    {
        $visit = Skein::query()->where('code', '7')->orderBy('id')->first();
        if (! $visit) {
            abort(404);
        }
        $visit->forceFill(['code' => 'visit'])->saveQuietly();
        return $next($request);
    }
}
"#,
    )
    .unwrap();
    let controller = http.join("Controllers/LoomController.php");
    let text = std::fs::read_to_string(&controller).unwrap();
    let at = text.find("public function loud(").unwrap();
    let end = at + text[at..].find("\n    }").unwrap() + 6;
    let asked = text[at..end]
        .replace("loud(", "asked(")
        .replace("->input(", "->query(");
    let direct = asked.replace("asked(", "direct(").replace("'looms.'.", "");
    std::fs::write(
        controller,
        format!(
            "{}\n    {asked}\n    {direct}{}",
            &text[..end],
            &text[end..]
        ),
    )
    .unwrap();

    let mut facts: Value = serde_json::from_slice(&std::fs::read(&o.php_facts).unwrap()).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    let loud = routes
        .iter()
        .find(|r| r["uri"] == "api/looms/loud")
        .unwrap()
        .clone();
    for (uri, action, writes) in [
        ("asked", "asked", false),
        ("visit", "loud", true),
        ("askvisit", "asked", true),
        ("directvisit", "direct", true),
    ] {
        let mut r = loud.clone();
        r["uri"] = json!(format!("api/looms/{uri}"));
        r["action"] = json!(format!("App\\Http\\Controllers\\LoomController@{action}"));
        r["order"] = json!(2000 + routes.len());
        if writes {
            for field in ["middleware", "middleware_expanded"] {
                r[field]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("App\\Http\\Middleware\\RecordVisit"));
            }
        }
        routes.push(r);
    }
    o.php_facts = dir.join("facts.json");
    std::fs::write(&o.php_facts, serde_json::to_vec(&facts).unwrap()).unwrap();
}

pub fn check_translation_keys(report: &Value, guard: &str) {
    for uri in ["loud", "asked", "visit", "askvisit", "directvisit"] {
        let id = format!("POST api/looms/{uri}");
        let route = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == format!("route:{id}"))
            .unwrap();
        assert_eq!(route["status"], "generated", "{route}");
        assert!(
            route["details"].get("stops_after_write").is_none(),
            "{route}"
        );
        assert_eq!(guard.contains(&id), uri.ends_with("visit"), "{id}");
    }
}

pub fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}
