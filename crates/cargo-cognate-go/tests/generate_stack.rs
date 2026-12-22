#![cfg(target_os = "linux")]

#[path = "../../cognate-gen/tests/common/generate_stack.rs"]
mod generate_stack;

const COMMAND: generate_stack::Command = generate_stack::Command {
    binary: env!("CARGO_BIN_EXE_cargo-cognate-go"),
    plugin: "cognate-go",
    options: &["--name", "fixture-go", "--cognate-go-path", "../go"],
};

#[test]
fn generate_with_a_small_main_stack() {
    let file = COMMAND.same_on_a_small_stack("diff-app", None, "main.go");
    assert!(file.contains("func main()"));
}

#[test]
fn generate_a_deep_expression_with_a_small_main_stack() {
    let nested = generate_stack::deep_expression::write;
    let path = "handlers/post_controller.go";
    let file = COMMAND.same_on_a_small_stack("translate-app", Some(nested), path);
    assert!(file.contains(&"php.StrToUpper(".repeat(generate_stack::deep_expression::DEPTH)));
}
