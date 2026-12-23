//! The global middleware of a package whose source was read (`http_middleware::GLOBAL_READ`) is
//! left out, and the report says so. With another source, or without `vendor/`, every route
//! answers 501. Both targets' tests check a copy of a fixture app with the packages' own files
//! (tests/fixtures/package-middleware, MIT, with their licences).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::{Kind, Status};
use serde_json::Value;

use crate::route_middleware::{copy, push, route_units};

const NIGHTWATCH: &str = "Laravel\\Nightwatch\\Hooks\\GlobalMiddleware";
const FILAMENT: &str = "Filament\\Notifications\\Http\\Middleware\\PublishNotifications";
/// A file of each package that decides it.
const FILES: &[(&str, &str)] = &[
    (
        NIGHTWATCH,
        "vendor/laravel/nightwatch/src/Hooks/GlobalMiddleware.php",
    ),
    (
        FILAMENT,
        "vendor/filament/notifications/src/NotificationMailbox.php",
    ),
];

/// How a target refuses the answers Filament's middleware may change.
pub struct Target {
    /// The files it changes in an app with `web` routes, besides `registers`.
    pub files: &'static [&'static str],
    /// The file that registers the check, and the registration.
    pub registers: (&'static str, &'static str),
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
    for (class, _) in FILES {
        push(&mut json["laravel"]["http_middleware"]["global"], class);
    }
    let changed = dir.path().join("facts.json");
    std::fs::write(&changed, json.to_string()).unwrap();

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
    for (class, _) in FILES {
        let (status, reasons) = middleware(&got, class).expect("in the report");
        assert_eq!(status, Status::KeptInPhp, "{class}");
        assert!(reasons.starts_with("skipped: "), "{class}: {reasons}");
        assert!(middleware(&plain, class).is_none(), "{class}");
    }
    let (now, was) = (code(&got), code(&plain));
    let mut differ: Vec<&str> = now
        .iter()
        .filter(|(path, text)| was.get(*path) != Some(*text))
        .map(|(path, _)| *path)
        .collect();
    assert!(was.keys().all(|path| now.contains_key(path)));
    let (registers, line) = target.registers;
    let mut expected: Vec<&str> = Vec::new();
    if web {
        expected.extend(target.files);
        expected.push(registers);
        assert_eq!(now[registers].matches(line).count(), 1, "{registers}");
    }
    differ.sort_unstable();
    expected.sort_unstable();
    assert_eq!(differ, expected);

    // One byte more in a package's file, then no file. An app with `web` routes may have some
    // that PHP keeps, whatever the middleware.
    for (class, file) in FILES {
        let path = to.join(file);
        let source = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{source}\n")).unwrap();
        refused(&generate(to.clone(), changed.clone()), class, web);
        std::fs::remove_file(&path).unwrap();
        refused(&generate(to.clone(), changed.clone()), class, web);
        std::fs::write(&path, source).unwrap();
    }
}

/// Every route the generated app answers is a 501 for `class`, and the report says why.
fn refused(got: &Generated, class: &str, some_kept: bool) {
    for (id, unit) in route_units(got) {
        assert_ne!(unit.status, Status::Generated, "{id}");
        if some_kept && unit.status != Status::Partial {
            continue;
        }
        assert_eq!(unit.status, Status::Partial, "{id}");
        let named = |r: &String| r.contains("middleware stubbed") && r.contains(class);
        assert!(unit.reasons.iter().any(named), "{id}: {:?}", unit.reasons);
    }
    let (status, reasons) = middleware(got, class).expect("in the report");
    assert_ne!(status, Status::KeptInPhp, "{class}");
    assert!(reasons.contains("`vendor/`"), "{class}: {reasons}");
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
