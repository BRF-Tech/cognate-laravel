//! An API resource shows a column cast to a string-backed enum as its case's value. An enum that
//! implements an interface may write its JSON another way, so its route isn't translated.

use std::path::Path;

use cognate_gen::Generated;
use cognate_gen::report::Status;

use crate::route_middleware::{copy, route_units};

/// `generate` takes the app and its php-facts.
pub fn check(generate: &dyn Fn(&Path, &Path) -> Generated, app: &Path, facts: &Path) {
    for (declaration, status) in [
        ("enum Wear: string", Status::Generated),
        (
            "enum Wear: string implements \\JsonSerializable",
            Status::Partial,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("app");
        copy(app, &to);
        let file = to.join("app/Enums/Wear.php");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("enum Wear: string"));
        std::fs::write(&file, text.replace("enum Wear: string", declaration)).unwrap();
        let got = generate(&to, facts);
        let unit = route_units(&got)["route:GET|HEAD api/books"];
        assert_eq!(unit.status, status, "{declaration}: {:?}", unit.gaps);
    }
}
