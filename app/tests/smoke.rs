use std::process::Command;

#[test]
fn test_codehud_without_arguments_exits_successfully() {
    let status = Command::new(env!("CARGO_BIN_EXE_codehud"))
        .status()
        .expect("codehud should start");

    assert!(status.success());
}
