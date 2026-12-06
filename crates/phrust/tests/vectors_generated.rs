//! The shared vector files (php/tests/fixtures/bridge-vectors.json and connector-vectors.json) are
//! exactly what tools/vectors/generate.py writes: an implementation of the signatures independent
//! of this crate, the PHP package and the Go module (Python's standard library only). So are the
//! copies of the connector vectors' signing parts in the generated apps' route-check tests.

use std::path::Path;
use std::process::Command;

/// The first of `python3` and `python` that is Python 3.8 or later.
fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|command| {
        Command::new(command)
            .args([
                "-I",
                "-c",
                "import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)",
            ])
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

#[test]
fn the_vector_files_are_what_the_independent_generator_writes() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/vectors/generate.py");
    let python = python().unwrap_or_else(|| {
        panic!("Python 3.8 or later is needed to check the vector files against tools/vectors/generate.py; neither `python3` nor `python` is one")
    });
    let output = Command::new(python)
        .arg("-I")
        .arg(&script)
        .output()
        .unwrap_or_else(|error| panic!("`{python}` didn't run tools/vectors/generate.py: {error}"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "tools/vectors/generate.py says a vector file differs from what it writes:\n{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The two vector files and the two templates' copies.
    assert_eq!(stdout.matches("same: ").count(), 4, "{stdout}");
}
