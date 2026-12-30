use std::process::Command;

#[test]
fn test_codehud_version_prints_and_exits_successfully() {
    let output = Command::new(env!("CARGO_BIN_EXE_codehud"))
        .arg("--version")
        .output()
        .expect("codehud should start");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("codehud {}", env!("CARGO_PKG_VERSION"))
    );
}
