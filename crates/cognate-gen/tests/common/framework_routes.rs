//! Laravel's health route, Sanctum's CSRF cookie route and `Route::view()` are answered by the
//! generated app, so an app with nothing else of a package's runs without the PHP app. Where the
//! generator can't prove the answer, the route goes to PHP as it did, and the report names it.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;
use serde_json::{Value, json};

use crate::route_middleware::{copy, route_units};

const UP: &str = "route:GET|HEAD up";
const COOKIE: &str = "route:GET|HEAD sanctum/csrf-cookie";
const ABOUT: &str = "route:GET|HEAD about";
const VIEW: &str = "Route::view('/about', 'about');";

struct Case {
    what: &'static str,
    /// The route file's call.
    call: &'static str,
    page: &'static str,
    listens: bool,
    /// The route PHP keeps.
    kept: Option<&'static str>,
}

const CASES: &[Case] = &[
    Case {
        what: "the three routes",
        call: VIEW,
        page: "<h1>About us</h1>\n",
        listens: false,
        kept: None,
    },
    Case {
        what: "a listener of the health check",
        call: VIEW,
        page: "<h1>About us</h1>\n",
        listens: true,
        kept: Some(UP),
    },
    Case {
        what: "a view with data",
        call: "Route::view('/about', 'about', ['team' => config('app.name')]);",
        page: "<h1>About us</h1>\n",
        listens: false,
        kept: Some(ABOUT),
    },
    Case {
        what: "data given after the call",
        call: "Route::view('/about', 'about')->defaults('data', ['team' => 'x']);",
        page: "<h1>About us</h1>\n",
        listens: false,
        kept: Some(ABOUT),
    },
    Case {
        what: "a view the generator can't convert",
        call: VIEW,
        page: "@livewire('team-list')\n",
        listens: false,
        kept: Some(ABOUT),
    },
];

pub fn route(uri: &str, action: &str, middleware: &[&str], defaults: Value) -> Value {
    json!({
        "domain": null, "method": "GET|HEAD", "uri": uri, "name": null, "action": action,
        "middleware": middleware, "path": null, "wheres": {}, "order": 900,
        "excluded_middleware": [], "scheme": null, "defaults": defaults,
        "middleware_expanded": middleware, "explicit_bindings": [], "bindings": [],
    })
}

/// `generate` takes the app and its php-facts; `bridge` is the file a bridge app has.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path, bridge: &str) {
    let mut facts: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    let list = json!({"type": "array"});
    facts["laravel"]["routes"].as_array_mut().unwrap().extend([
        route(
            "up",
            "Illuminate\\Foundation\\Http\\HealthCheck",
            &[],
            json!([]),
        ),
        route(
            "sanctum/csrf-cookie",
            "Laravel\\Sanctum\\Http\\Controllers\\CsrfCookieController@show",
            &["web"],
            json!([]),
        ),
        route(
            "about",
            "Illuminate\\Routing\\ViewController",
            &["web"],
            json!([
                ["view", "about"],
                ["data", list],
                ["status", 200],
                ["headers", list]
            ]),
        ),
    ]);
    for case in CASES {
        let what = case.what;
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        let write = |path: &str, text: &str| {
            let path = to.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "routes/pages.php",
            &format!(
                "<?php\n\nuse Illuminate\\Support\\Facades\\Route;\n\n{}\n",
                case.call
            ),
        );
        write("resources/views/about.blade.php", case.page);
        if case.listens {
            write(
                "app/Listeners/CheckDisk.php",
                "<?php\n\nnamespace App\\Listeners;\n\nuse Illuminate\\Foundation\\Events\\DiagnosingHealth;\n\nclass CheckDisk\n{\n    public function handle(DiagnosingHealth $event): void\n    {\n    }\n}\n",
            );
        }
        let facts_file = dir.path().join("php-facts.json");
        std::fs::write(&facts_file, facts.to_string()).unwrap();
        let got = generate(&to, &facts_file);

        let units = route_units(&got);
        for id in [UP, COOKIE, ABOUT] {
            let unit = units[id];
            if case.page.starts_with("@livewire") && id == ABOUT {
                let why = &unit.bridged[0].how;
                assert!(why.contains("not translated here: "), "{what}: {why}");
            }
            // PHP answers the one that is kept.
            let status = if case.kept == Some(id) {
                Status::Forwarded
            } else {
                Status::Generated
            };
            assert_eq!(
                unit.status,
                status,
                "{what}: {id}: {:?}",
                unit.gaps
            );
            assert_eq!(
                !unit.bridged.is_empty(),
                case.kept == Some(id),
                "{what}: {id}"
            );
        }
        // By its name in the report, so the test also compiles where the field is missing.
        let report = serde_json::to_value(&got.report).unwrap();
        let parts: Vec<&str> = report["needs_php"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["part"].as_str())
            .collect();
        assert_eq!(parts, Vec::from_iter(case.kept), "{what}");
        assert_eq!(
            got.files.iter().any(|f| f.path == bridge),
            case.kept.is_some(),
            "{what}: {bridge}"
        );
        let summary = cognate_gen::summary(&got.report);
        let answer = match case.kept {
            None => "needs the PHP app: no".to_owned(),
            Some(id) => format!("\n  {id}: "),
        };
        assert!(summary.contains(&answer), "{what}: {summary}");
    }
}
