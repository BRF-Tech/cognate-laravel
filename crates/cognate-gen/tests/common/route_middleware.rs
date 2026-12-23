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
        what: "input the app leaves untrimmed",
        change: |http, _| http["settings"]["trim"]["except"] = json!(["note"]),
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
