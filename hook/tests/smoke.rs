use std::process::{Command, Stdio};

#[test]
fn test_codehud_hook_without_input_exits_successfully_and_prints_nothing() {
    let output = Command::new(env!("CARGO_BIN_EXE_codehud-hook"))
        .stdin(Stdio::null())
        .output()
        .expect("codehud-hook should start");

    assert!(output.status.success());
    assert!(output.stdout.is_empty());
}
