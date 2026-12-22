#![cfg(target_os = "linux")]

#[path = "../../cognate-gen/tests/common/generate_stack.rs"]
mod generate_stack;

const COMMAND: generate_stack::Command = generate_stack::Command {
    binary: env!("CARGO_BIN_EXE_cargo-cognate"),
    plugin: "cognate",
    options: &["--name", "fixture-rust", "--cognate-path", "../cognate"],
};

#[test]
fn generate_with_a_small_main_stack() {
    let file = COMMAND.same_on_a_small_stack("diff-app", None, "src/main.rs");
    assert!(file.contains("fn main()"));
}

#[test]
fn generate_a_deep_expression_with_a_small_main_stack() {
    let nested = generate_stack::deep_expression::write;
    let path = "src/http/handlers/post_controller.rs";
    let file = COMMAND.same_on_a_small_stack("translate-app", Some(nested), path);
    assert_eq!(
        file.matches(".to_ascii_uppercase()").count(),
        generate_stack::deep_expression::DEPTH
    );
}
