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

#[test]
fn installing_for_an_external_sdk_cannot_fall_back_to_installing_every_tool() {
    let dir = std::env::temp_dir().join(format!("blinkwright-plan-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir)
            .env("BLINKWRIGHT_CONFIG", dir.join("config"));
        cmd
    };
    let report = cli()
        .args(["install", "--board", "esp32", "--json"])
        .output()
        .unwrap();
    assert!(report.status.success());
    let json: Value = serde_json::from_slice(&report.stdout).unwrap();
    let checks = json.as_array().unwrap();
    assert!(checks.iter().all(|c| c["package"].is_null()));
    assert!(checks.iter().any(|c| c["name"] == "xtensa-esp-elf-gcc"));
    assert!(
        !cli()
            .args(["install", "--board", "esp32", "compiler"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let mut mcp = cli()
        .args(["mcp", "--allow", "modify"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let call = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"install_starter_tool","arguments":{"board":"esp32","package":"https://invalid.example/tool"}}}"#;
    writeln!(mcp.stdin.take().unwrap(), "{call}").unwrap();
    let reply: Value = serde_json::from_slice(&mcp.wait_with_output().unwrap().stdout).unwrap();
    assert_eq!(reply["result"]["isError"], true);
    assert!(!dir.join("config/tools").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cubemx_import_requires_confirmation_and_has_one_writer() {
    let dir = std::env::temp_dir().join(format!("blinkwright-cube-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir);
        cmd
    };
    let source = "\u{feff}Mcu.CPN=STM32F401RET6\r\n";
    fs::write(dir.join("board.ioc"), source).unwrap();
    fs::write(dir.join("CMakeLists.txt"), "file(WRITE ran.txt bad)").unwrap();
    let output = cli().args(["cubemx", "--json"]).output().unwrap();
    let info: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(info["chip"], "STM32F401RE");
    assert!(
        !cli()
            .args(["cubemx", "--import", "STM32F446RE"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let file = dir.join("blinkwright.toml");
    assert!(!file.exists());
    for level in ["control", "modify"] {
        let mut process = cli()
            .args(["mcp", "--allow", level])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"import_cubemx","arguments":{"expected_chip":"STM32F401RE"}}}"#;
        writeln!(process.stdin.take().unwrap(), "{request}").unwrap();
        let output = process.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            reply["result"]["isError"] == true,
            level != "modify",
            "{reply}"
        );
        assert_eq!(file.exists(), level == "modify");
    }
    let expected = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let import = || {
        cli()
            .args(["cubemx", "--import", "STM32F401RE"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut a = import();
    let mut b = import();
    assert_ne!(a.wait().unwrap().success(), b.wait().unwrap().success());
    assert_eq!(fs::read(file).unwrap(), expected);
    assert_eq!(fs::read_to_string(dir.join("board.ioc")).unwrap(), source);
    assert!(!dir.join("ran.txt").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn chip_sources_are_observable_and_plain_json_stays_compatible() {
    let dir = std::env::temp_dir().join(format!("blinkwright-chips-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let db = dir.join("families.xml");
    fs::write(
        &db,
        r#"<Family><Mcu RPN="STM32TEST01" PackageName="QFN"><Ram>32</Ram></Mcu></Family>"#,
    )
    .unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir).env("STM32CUBEMX_DB", &db);
        cmd
    };
    let output = cli()
        .args(["chips", "stm32test01", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        serde_json::json!(["STM32TEST01"])
    );
    let output = cli()
        .args(["chips", "qfn", "--sources", "--json"])
        .output()
        .unwrap();
    let sources: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(sources[0]["sources"][0], "STM32CubeMX");
    assert_eq!(sources[0]["cube_variants"][0]["ram_kib"], 32);
    let mut observer = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_chips","arguments":{"text":"stm32test01"}}}"#;
    writeln!(observer.stdin.take().unwrap(), "{request}").unwrap();
    let output = observer.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(content).unwrap()["chips"],
        sources
    );
    if let Ok(client) = client::Client::connect_existing(&dir, |_| {}) {
        client.call(&api::Shutdown {}).unwrap();
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bytes_in_cli_and_mcp_are_file_offsets_and_observers_stay_in_the_project() {
    let dir = std::env::temp_dir().join(format!("blinkwright-pages-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let folder = dir.join("project");
    fs::create_dir(&folder).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&folder);
        cmd
    };
    fs::write(folder.join("image.bin"), [1, 2, 3, 4]).unwrap();
    fs::write(dir.join("private.bin"), [5, 6, 7, 8]).unwrap();
    fs::write(folder.join("private.txt"), "text").unwrap();
    let result = cli()
        .args(["bytes", "image.bin", "--offset", "0x2", "--json"])
        .output()
        .unwrap();
    let expected = serde_json::json!({"offset":2,"size":4,"data":[3,4]});
    assert_eq!(
        serde_json::from_slice::<Value>(&result.stdout).unwrap(),
        expected
    );
    let read = |file: &str| {
        let mut mcp = cli()
            .args(["mcp", "--allow", "observe"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let request = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"read_binary_page","arguments":{"file":file,"offset":2}}});
        writeln!(mcp.stdin.take().unwrap(), "{request}").unwrap();
        let output = mcp.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        reply["result"].clone()
    };
    let reply = read("image.bin");
    assert_eq!(
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap(),
        expected
    );
    assert_eq!(read("../private.bin")["isError"], true);
    assert_eq!(read("private.txt")["isError"], true);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("private.bin"), folder.join("link.bin")).unwrap();
        assert_eq!(read("link.bin")["isError"], true);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_and_mcp_generate_matching_customized_firmware() {
    let root = std::env::temp_dir().join(format!("blinkwright-profile-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&root);
        cmd
    };
    let output = cli()
        .args([
            "new",
            "first",
            "--board",
            "stm32f401cc",
            "--release",
            "--analyze",
            "--probe",
            "stlink",
            "--define",
            "USE_UART",
            "--define",
            "LEVEL=2",
            "--optimization",
            "Os",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut mcp = cli()
        .args(["mcp", "--allow", "modify"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"create_project","arguments":{"name":"second","board":"stm32f401cc","options":{"analyze":true,"release":true,"probe":"stlink","optimization":"Os","defines":["USE_UART","LEVEL=2"]}}}});
    writeln!(mcp.stdin.take().unwrap(), "{request}").unwrap();
    let out = mcp.wait_with_output().unwrap();
    assert!(out.status.success());
    for name in ["first", "second"] {
        let dir = root.join(name);
        let p = project::Project::load(&dir).unwrap();
        assert_eq!(p.debug.probe, "stlink");
        assert_eq!(p.build.program, "build/release/firmware.elf");
        assert!(p.build.command.contains("--preset release"));
        let text = fs::read_to_string(dir.join("CMakeLists.txt")).unwrap();
        assert!(text.contains("application code\" ON)") && text.contains("-fanalyzer"));
        assert!(text.contains("-Os") && text.contains("USE_UART LEVEL=2"));
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn linker_drafts_match_without_writes() {
    let dir = std::env::temp_dir().join(format!("blinkwright-draft-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("memory.ld");
    let source = "MEMORY\n{\n RAM (rwx) : ORIGIN = 0x20000000, LENGTH = 96K\n}\n";
    fs::write(&path, source).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir);
        cmd
    };
    let out = cli()
        .args([
            "preview",
            "memory.ld",
            "--region",
            "RAM",
            "0x20000000",
            "64K",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let draft = String::from_utf8(out.stdout).unwrap();
    assert_eq!(draft, source.replace("96K", "64K"));
    let mut mcp = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let req = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"preview_file","arguments":{"file":"memory.ld","region":{"name":"RAM","origin":"0x20000000","length":"64K"}}}});
    writeln!(mcp.stdin.take().unwrap(), "{req}").unwrap();
    let reply: Value = serde_json::from_slice(&mcp.wait_with_output().unwrap().stdout).unwrap();
    let value: Value =
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(value["draft"], draft);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hooks_require_local_approval_for_each_root() {
    let dir = std::env::temp_dir().join(format!("blinkwright-local-{}", std::process::id()));
    let other = dir.join("other");
    fs::create_dir_all(&other).unwrap();
    let cli = |folder: &std::path::Path| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(folder)
            .env("BLINKWRIGHT_CONFIG", dir.join("config"));
        cmd
    };
    let args = serde_json::json!([std::env::current_exe().unwrap(), "private argument"]);
    assert!(
        cli(&dir)
            .args(["hooks", "--before", &args.to_string()])
            .output()
            .unwrap()
            .status
            .success()
    );
    let read = |path: &std::path::Path| {
        serde_json::from_slice::<Value>(&cli(path).arg("hooks").output().unwrap().stdout).unwrap()
    };
    assert_eq!(read(&dir)["before"], args);
    assert_eq!(read(&other)["before"], serde_json::json!([]));
    let mut mcp = cli(&dir)
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let req = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"build_hooks","arguments":{}}});
    writeln!(mcp.stdin.take().unwrap(), "{req}").unwrap();
    let reply: Value = serde_json::from_slice(&mcp.wait_with_output().unwrap().stdout).unwrap();
    let value: Value =
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(value, serde_json::json!({"before":true,"after":false}));
    assert!(
        cli(&dir)
            .args(["hooks", "--clear"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(read(&dir)["before"], serde_json::json!([]));
    fs::remove_dir_all(dir).unwrap();
}
