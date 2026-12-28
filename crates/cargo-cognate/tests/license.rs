//! A published package and the Go module carry only their own directory, so each has a copy of the
//! repository's LICENSE. The copies must stay the same as the original.

use std::fs;
use std::path::Path;

#[test]
fn every_published_package_carries_the_repositorys_license() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let license = fs::read_to_string(root.join("LICENSE")).unwrap();
    let mut packages = vec![root.join("go")];
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        let dir = entry.unwrap().path();
        let Ok(manifest) = fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        if !manifest.lines().any(|line| line == "publish = false") {
            packages.push(dir);
        }
    }
    assert_eq!(packages.len(), 9, "{packages:?}");
    for dir in packages {
        let copy = fs::read_to_string(dir.join("LICENSE")).unwrap_or_default();
        assert!(
            copy == license,
            "{} isn't a copy of LICENSE",
            dir.join("LICENSE").display()
        );
    }
}
