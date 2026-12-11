use std::process::Command;

#[test]
fn test_codehud_hook_without_arguments_exits_successfully() {
    let status = Command::new(env!("CARGO_BIN_EXE_codehud-hook"))
        .status()
        .expect("codehud-hook should start");

    assert!(status.success());
}
