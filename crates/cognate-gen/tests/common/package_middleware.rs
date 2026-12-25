//! The global middleware of a package whose source was read (`http_middleware::GLOBAL_READ`) is
//! left out or applied, and the report says so. With another source, or without `vendor/`, every route
//! answers 501. Both targets' tests check a copy of a fixture app with the packages' own files
//! (tests/fixtures/package-middleware, MIT, with their licences).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::{Kind, Status};
use serde_json::Value;

use crate::route_middleware::{ROUTE, copy, push, route_units};
use crate::throttled_routes::replace;

const NIGHTWATCH: &str = "Laravel\\Nightwatch\\Hooks\\GlobalMiddleware";
const FILAMENT: &str = "Filament\\Notifications\\Http\\Middleware\\PublishNotifications";
const REDIRECTS: &str = "Inertia\\Middleware\\EnsureGetOnRedirect";
const DEFERRED: &str = "Inertia\\Middleware\\EnsureDeferredCallbacksRun";
/// Each class, its package, one of the files that decide it and whether it is applied.
const FILES: &[(&str, &str, &str, bool)] = &[
    (
        NIGHTWATCH,
        "laravel/nightwatch",
        "src/Hooks/GlobalMiddleware.php",
        false,
    ),
    (
        FILAMENT,
        "filament/notifications",
        "src/NotificationMailbox.php",
        false,
    ),
    (
        REDIRECTS,
        "inertiajs/inertia-laravel",
        "src/Middleware/EnsureGetOnRedirect.php",
        true,
    ),
    (
        DEFERRED,
        "inertiajs/inertia-laravel",
        "src/Middleware/EnsureDeferredCallbacksRun.php",
        false,
    ),
];

/// Everything in Laravel 11 to 13 that queues a deferred callback during a request, but the queue
/// drivers (`queue_drivers.rs`): `EnsureDeferredCallbacksRun` is left out because no translated
/// handler does.
const DEFERS: &[&str] = &[
    "defer(fn () => 1);",
    "\\Illuminate\\Support\\defer(fn () => 1);",
    "\\Illuminate\\Support\\Facades\\Cache::flexible('queue', [5, 10], fn () => 1);",
    "\\Illuminate\\Support\\Facades\\Concurrency::defer([fn () => 1]);",
    "\\Illuminate\\Support\\Facades\\Http::batch(fn ($batch) => [])->defer();",
];

/// How a target applies Inertia's middleware and refuses the answers Filament's may change.
pub struct Target {
    /// The files it writes or changes for Inertia's, besides `registers`.
    pub files: &'static [&'static str],
    /// The files it writes for Filament's in an app with `web` routes.
    pub web_files: &'static [&'static str],
    /// The file that registers both.
    pub registers: &'static str,
    /// The registrations, Inertia's first.
    pub lines: [&'static str; 2],
}

/// `generate` with the app and the facts at these paths.
pub type Generate<'a> = &'a dyn Fn(PathBuf, PathBuf) -> Generated;

/// Checks the fixture at `app` with `facts`; `web` when it has `web` routes.
pub fn check(app: &Path, facts: &Path, web: bool, target: &Target, generate: Generate<'_>) {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("app");
    copy(app, &to);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../cognate-gen/tests/fixtures/package-middleware"),
        &to,
    );
    let mut json: Value = serde_json::from_str(&std::fs::read_to_string(facts).unwrap()).unwrap();
    for (class, ..) in FILES {
        push(&mut json["laravel"]["http_middleware"]["global"], class);
    }
    let changed = dir.path().join("facts.json");
    std::fs::write(&changed, json.to_string()).unwrap();
    let packages: Vec<Value> = FILES
        .iter()
        .map(|(_, name, ..)| serde_json::json!({ "name": name, "version": "v9.8.7" }))
        .collect();
    std::fs::create_dir_all(to.join("vendor/composer")).unwrap();
    std::fs::write(
        to.join("vendor/composer/installed.json"),
        serde_json::json!({ "packages": packages }).to_string(),
    )
    .unwrap();

    let plain = generate(to.clone(), facts.to_path_buf());
    let got = generate(to.clone(), changed.clone());
    // The routes and every file but the registration are the ones without the middleware.
    let (units, before) = (route_units(&got), route_units(&plain));
    assert!(!units.is_empty());
    for (id, unit) in &units {
        assert_eq!(
            serde_json::to_string(unit).unwrap(),
            serde_json::to_string(before[id]).unwrap()
        );
    }
    for (class, _, _, applied) in FILES {
        let (status, reasons) = middleware(&got, class).expect("in the report");
        let (expected, how) = if *applied {
            (Status::Generated, "applied: ")
        } else {
            (Status::KeptInPhp, "skipped: ")
        };
        assert_eq!(status, expected, "{class}");
        assert!(reasons.starts_with(how), "{class}: {reasons}");
        assert!(middleware(&plain, class).is_none(), "{class}");
    }
    let (now, was) = (code(&got), code(&plain));
    let mut differ: Vec<&str> = now
        .iter()
        .filter(|(path, text)| was.get(*path) != Some(*text))
        .map(|(path, _)| *path)
        .collect();
    assert!(was.keys().all(|path| now.contains_key(path)));
    let mut expected: Vec<&str> = target.files.to_vec();
    expected.push(target.registers);
    if web {
        expected.extend(target.web_files);
    }
    for (line, times) in target.lines.iter().zip([1, usize::from(web)]) {
        assert_eq!(now[target.registers].matches(line).count(), times, "{line}");
    }
    differ.sort_unstable();
    expected.sort_unstable();
    assert_eq!(differ, expected);

    // One byte more in a package's file, then no file. An app with `web` routes may have some
    // that PHP keeps, whatever the middleware.
    for (class, package, file, _) in FILES {
        let path = to.join("vendor").join(package).join(file);
        let source = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{source}\n")).unwrap();
        let named = format!("`{package}` v9.8.7");
        let why = [named.as_str(), file, "Install one of those"];
        refused(&generate(to.clone(), changed.clone()), class, &why, web);
        std::fs::remove_file(&path).unwrap();
        let named = format!("`{package}`");
        let why = [named.as_str(), file, "composer install"];
        refused(&generate(to.clone(), changed.clone()), class, &why, web);
        std::fs::write(&path, source).unwrap();
    }
}

/// Every route the generated app answers is a 501 for `class`, and the report says why.
fn refused(got: &Generated, class: &str, why: &[&str], some_kept: bool) {
    for (id, unit) in route_units(got) {
        assert_ne!(unit.status, Status::Generated, "{id}");
        if some_kept && unit.status != Status::Partial {
            continue;
        }
        assert_eq!(unit.status, Status::Partial, "{id}");
        let named = |r: &String| r.contains("middleware stubbed") && r.contains(class);
        assert!(unit.reasons.iter().any(named), "{id}: {:?}", unit.reasons);
    }
    let id = format!("middleware:{class}");
    let unit = got.report.units.iter().find(|u| u.id == id).unwrap();
    assert_ne!(unit.status, Status::KeptInPhp, "{class}");
    let text = serde_json::to_string(unit).unwrap();
    for part in why {
        assert!(text.contains(part), "{class}: {part} in {text}");
    }
}

/// Exercise the shared scope check through both targets, including the handler that reads the model.
pub fn check_versions(app: &Path, facts: &Path, generate: Generate<'_>) {
    for (locked, version, legacy, allowed) in [
        (false, Some("v3.10.1"), false, true),
        (false, Some("v3.10.1"), true, true),
        (true, Some("v3.11.0"), false, false),
        (true, Some("dev-main"), false, false),
        (true, None, false, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        if !locked {
            std::fs::remove_file(to.join("composer.lock")).unwrap();
        }
        let vendor = to.join("vendor/composer");
        std::fs::create_dir_all(&vendor).unwrap();
        let packages = serde_json::json!([
            {"name":"stancl/tenancy", "version":version},
            {"name":"stancl/virtualcolumn", "version":"v1.5.0"}
        ]);
        let installed = if legacy {
            packages
        } else {
            serde_json::json!({"packages":packages})
        };
        std::fs::write(vendor.join("installed.json"), installed.to_string()).unwrap();
        let got = generate(to, facts.to_path_buf());
        let unit = |id: &str| got.report.units.iter().find(|u| u.id == id).unwrap();
        let model = unit("model:App\\Models\\Tenant");
        let handler = unit("handler:App\\Http\\Controllers\\NoteController@board");
        if allowed {
            assert_eq!(model.status, Status::Generated, "{:?}", model.reasons);
            assert_eq!(handler.status, Status::Generated, "{:?}", handler.reasons);
        } else {
            assert_eq!(model.status, Status::KeptInPhp);
            assert_eq!(handler.status, Status::Partial);
            assert!(model.reasons.join(" ").contains("stancl/tenancy"));
            assert!(
                serde_json::to_string(handler)
                    .unwrap()
                    .contains("stancl/tenancy")
            );
        }
    }
}

/// No handler that queues a deferred callback is translated in full. The app is tx-app.
pub fn check_defers(app: &Path, facts: &Path, generate: Generate<'_>) {
    for call in DEFERS {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        let answer =
            "        return response()->json(['connection' => config('queue.default')]);\n";
        replace(
            &to.join("app/Http/Controllers/OrderController.php"),
            answer,
            &format!("        {call}\n\n{answer}"),
        );
        let got = generate(to, facts.to_path_buf());
        assert_eq!(route_units(&got)[ROUTE].status, Status::Partial, "{call}");
    }
}

/// The status and the reasons of the report's unit for the middleware `class`.
fn middleware(g: &Generated, class: &str) -> Option<(Status, String)> {
    let id = format!("middleware:{class}");
    let unit = g
        .report
        .units
        .iter()
        .find(|u| u.kind == Kind::Middleware && u.id == id)?;
    Some((unit.status, unit.reasons.join("; ")))
}

/// The generated files without `cognate/` (the report and what is written from it).
fn code(g: &Generated) -> BTreeMap<&str, &str> {
    g.files
        .iter()
        .filter(|f| !f.path.starts_with("cognate/"))
        .map(|f| (f.path.as_str(), f.contents.as_str()))
        .collect()
}
