//! A command's `generate` with the main stack it inherits and with one of 1 MiB: the same exit,
//! the same output, the same files.

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process;

#[path = "deep_expression.rs"]
pub mod deep_expression;

/// A run takes seconds; the limit only ends one that hangs.
const LIMIT: &str = "600s";

pub struct Command {
    pub binary: &'static str,
    /// The name Cargo passes first.
    pub plugin: &'static str,
    pub options: &'static [&'static str],
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Command {
    /// Generates `fixture`, or what `write` makes of it, on both stacks; the generated `file`.
    pub fn same_on_a_small_stack(
        &self,
        fixture: &str,
        write: Option<fn(&Path, &Path) -> PathBuf>,
        file: &str,
    ) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let facts = root.join("crates/cognate-gen/tests/fixtures").join(fixture);
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(tmp).unwrap();
        let path = tmp.join(format!("{}-{fixture}-{}", self.plugin, process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let scratch = Scratch(path);
        let app = match write {
            Some(write) => write(&facts, &scratch.0),
            None => root.join("php/tests/fixtures").join(fixture),
        };

        // Separate working directories keep --out and the printed paths identical.
        let run = |name: &str, limited: bool| {
            let dir = scratch.0.join(name);
            fs::create_dir(&dir).unwrap();
            let mut command = process::Command::new("timeout");
            command.args(["-k", "5s", LIMIT]);
            if limited {
                // The executable and every argument are positional parameters.
                command.args([
                    "/bin/sh",
                    "-c",
                    r#"ulimit -c 0 && ulimit -s 1024 && exec "$@""#,
                    "generate",
                ]);
            }
            command
                .current_dir(&dir)
                .arg(self.binary)
                .args([self.plugin, "generate"])
                .arg(&app)
                .arg("--php-facts")
                .arg(facts.join("php-facts.json"))
                .arg("--schema")
                .arg(facts.join("schema.json"));
            let diff = facts.join("diff.json");
            if diff.is_file() {
                command.arg("--diff").arg(diff);
            }
            let result = command
                .args(self.options)
                .args(["--out", "generated"])
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{name} exited with {}\n{}",
                result.status,
                String::from_utf8_lossy(&result.stderr)
            );
            (dir.join("generated"), result)
        };

        // The small one first: it is what a too deep recursion ends.
        let (small, actual) = run("small", true);
        let (normal, expected) = run("normal", false);
        assert!(actual.stdout == expected.stdout, "stdout changed");
        assert!(actual.stderr == expected.stderr, "stderr changed");
        let status = process::Command::new("diff")
            .args(["-qr", "--no-dereference", "--"])
            .arg(&normal)
            .arg(&small)
            .status()
            .unwrap();
        assert!(status.success(), "generated trees differ ({status})");
        fs::read_to_string(small.join(file)).unwrap()
    }
}
