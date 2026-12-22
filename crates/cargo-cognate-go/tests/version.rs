use std::process::Command;

use cognate_gen::target::Target;

#[test]
fn version_prints_the_cli_and_the_generated_framework_release() {
    let version = env!("CARGO_PKG_VERSION");
    let framework = cognate_go_gen::LaravelGo::default().version();
    let expected = format!("cargo-cognate-go {version}\nlaravel-go ({framework})\n");
    for flag in ["version", "-V", "--version"] {
        for cargo in [false, true] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-cognate-go"));
            if cargo {
                command.arg("cognate-go");
            }
            let output = command.arg(flag).output().unwrap();
            assert!(output.status.success(), "{flag} via cargo={cargo}");
            assert!(output.stderr.is_empty());
            assert_eq!(output.stdout, expected.as_bytes());
        }
    }
}
