//! The shared vector files (php/tests/fixtures/bridge-vectors.json and connector-vectors.json) are
//! exactly what tools/vectors/generate.py writes: an implementation of the signatures independent
//! of this crate, the PHP package and the Go module (Python's standard library only).

use std::path::Path;
use std::process::Command;

#[test]
fn the_vector_files_are_what_the_independent_generator_writes() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/vectors/generate.py");
    let output = Command::new("python3")
        .arg("-I")
        .arg(&script)
        .output()
        .unwrap_or_else(|error| {
            panic!("python3 is needed to check the vector files against tools/vectors/generate.py: {error}")
        });
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "tools/vectors/generate.py says a vector file differs from what it writes:\n{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(stdout.matches("same: ").count(), 2, "{stdout}");
}
