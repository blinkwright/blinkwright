//! Exercise both public entry points without an installed SDK or probe.
use serde_json::Value;
use std::{
    fs,
    io::Write as _,
    process::{Command, Stdio},
};

#[test]
fn cli_and_mcp_share_offline_starters() {
    let dir = std::env::temp_dir().join(format!("blinkwright-new-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir);
        cmd
    };
    let result = cli()
        .args(["starters", "--board", "esp32c6-feather", "--json"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let checks: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(
        checks
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "riscv32-esp-elf-gcc")
    );
    let mut observer = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"check_starter","arguments":{"board":"esp32c6-feather"}}}"#;
    writeln!(observer.stdin.take().unwrap(), "{request}").unwrap();
    let output = observer.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(content).unwrap(), checks);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let args = ["new", "first", "--board", "emulator", "--json"];
    let result = cli().args(args).output().unwrap();
    assert!(result.status.success());
    let json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(json["starter"]["id"], "emulator");
    let file = dir.join("first/src/main.c");
    fs::write(&file, "my changes").unwrap();
    assert!(!cli().args(args).output().unwrap().status.success());
    assert_eq!(fs::read_to_string(file).unwrap(), "my changes");
    for level in ["observe", "control", "modify"] {
        let mut process = cli()
            .args(["mcp", "--allow", level])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let call = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"create_project","arguments":{"name":"second","board":"nucleo-f401re"}}}"#;
        writeln!(process.stdin.take().unwrap(), "{call}").unwrap();
        let output = process.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            reply["result"]["isError"] == true,
            level != "modify",
            "{reply}"
        );
        assert_eq!(dir.join("second/src/main.c").exists(), level == "modify");
    }
    fs::remove_dir_all(dir).unwrap();
}
