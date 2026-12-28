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
        .args(["starters", "--board", "esp32c6", "--json"])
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
    let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"check_starter","arguments":{"board":"esp32c6"}}}"#;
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
fn tells_what_a_project_of_another_tool_needs() {
    let dir = std::env::temp_dir().join(format!("blinkwright-needs-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let needs = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir)
            .env("BLINKWRIGHT_CONFIG", dir.join("config"));
        cmd.args(["needs", "--json"]).output().unwrap()
    };
    fs::write(dir.join("Makefile"), "CC = arm-none-eabi-gcc\n").unwrap();
    let output = needs();
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["made_with"], "a makefile");
    let checks = json["checks"].as_array().unwrap();
    let is_missing = |check: &&Value| check["purpose"] == "build" && check["found"] == false;
    // A script sees from the code whether the project can be built.
    assert_eq!(
        output.status.success(),
        !checks.iter().any(|check| is_missing(&check))
    );

    fs::remove_file(dir.join("Makefile")).unwrap();
    fs::write(dir.join("app.ioc"), "Mcu.CPN=STM32F401RET6\n").unwrap();
    let json: Value = serde_json::from_slice(&needs().stdout).unwrap();
    assert_eq!(json["made_with"], "STM32CubeMX");
    fs::remove_dir_all(dir).unwrap();
}

/// With a script in place of the compiler, so that only make is needed.
#[cfg(unix)]
#[test]
fn builds_a_makefile_and_knows_its_calls() {
    use std::os::unix::fs::PermissionsExt as _;
    let make = Command::new("make").arg("--version").output();
    if make.is_err() {
        eprintln!("skipped: make is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("blinkwright-make-{}", std::process::id()));
    fs::create_dir_all(dir.join("tools")).unwrap();
    let dir = dunce::canonicalize(dir).unwrap();
    let compiler = dir.join("tools/arm-none-eabi-gcc");
    // Writes the file behind `-o`, which comes last.
    fs::write(
        &compiler,
        "#!/bin/sh\nfor last; do :; done\n: > \"$last\"\n",
    )
    .unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    let makefile = "CC = /nowhere/bin/arm-none-eabi-gcc\nall: build/app.elf\n\
                    build/app.elf: build/main.o\n\t@$(CC) $^ -o $@\n\
                    build/%.o: %.c\n\t@mkdir -p build\n\t@$(CC) -c -DSPEED=3 $< -o $@\n\
                    help:\n\t@echo targets\n";
    fs::write(dir.join("Makefile"), makefile).unwrap();
    fs::write(dir.join("main.c"), "").unwrap();
    let config = dir.join("config");
    fs::create_dir(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        format!("[tools]\ncompiler = {compiler:?}\n"),
    )
    .unwrap();
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        command.current_dir(&dir).env("BLINKWRIGHT_CONFIG", &config);
        let output = command.args(arguments).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr)
    };
    let text = run(&["build"]);
    assert!(text.contains("$ make CC=arm-none-eabi-gcc"), "{text}");
    assert!(dir.join("build/app.elf").is_file(), "{text}");
    let calls = fs::read_to_string(dir.join("build/compile_commands.json")).unwrap();
    let calls: Value = serde_json::from_str(&calls).unwrap();
    assert_eq!(calls.as_array().unwrap().len(), 1);
    assert_eq!(calls[0]["file"], "main.c");
    assert_eq!(calls[0]["arguments"][2], "-DSPEED=3");
    assert!(run(&["build-plan", "main.c"]).contains("-DSPEED=3"));

    // A makefile that first only lists its targets.
    fs::remove_dir_all(dir.join("build")).unwrap();
    fs::write(dir.join("Makefile"), format!("first: help\n{makefile}")).unwrap();
    let text = run(&["build"]);
    assert!(text.contains("compiles nothing"), "{text}");
    if let Ok(client) = client::Client::connect_existing(&dir, |_| {}) {
        client.call(&api::Shutdown {}).unwrap();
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
    let needs = cli()
        .args(["starters", "--board", "esp32", "--json"])
        .output()
        .unwrap();
    let needs: Vec<Value> = serde_json::from_slice(&needs.stdout).unwrap();
    if needs.iter().any(|check| !check["package"].is_null()) {
        // The next command would download all of it.
        eprintln!("skipped: no ESP-IDF outside of Blinkwright");
        return fs::remove_dir_all(dir).unwrap();
    }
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
fn offers_the_cube_package_until_it_is_there() {
    let dir = std::env::temp_dir().join(format!("blinkwright-hal-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let check = |custom: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_blinkwright"))
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("USERPROFILE", &dir)
            .env("BLINKWRIGHT_CONFIG", dir.join("config"))
            .env("STM32CUBE_F4_ROOT", custom)
            .args(["starters", "--board", "nucleo-f401re-hal", "--json"])
            .output()
            .unwrap();
        let checks: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        let mut checks = checks.into_iter();
        checks.find(|check| check["name"] == "STM32CubeF4").unwrap()
    };
    let missing = check("");
    assert_eq!(missing["found"], false);
    assert_eq!(missing["install"], "blinkwright install cube-f4");
    let package = &missing["package"];
    assert_eq!(package["id"], "stm32cube-f4-1.29.0");
    assert!(package.get("licence").is_none() && package.get("sha256").is_none());
    assert_eq!(package["parts"].as_array().unwrap().len(), 5);
    // The user's own folder wins, so a download would not help.
    let wrong = check(dir.to_str().unwrap());
    assert!(wrong["package"].is_null() && wrong["instructions"].is_string());

    let package = dir.join("config/tools/stm32cube-f4-1.29.0");
    for file in [
        "CMSIS/Include/core_cm4.h",
        "CMSIS/Device/ST/STM32F4xx/Include/stm32f401xe.h",
        "CMSIS/Device/ST/STM32F4xx/Source/Templates/system_stm32f4xx.c",
        "STM32F4xx_HAL_Driver/Inc/stm32f4xx_hal.h",
        "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal.c",
        "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal_cortex.c",
        "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal_gpio.c",
    ] {
        let path = package.join("Drivers").join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let manifest = r#"<PackDescription Release="FW.F4.1.29.0"/>"#;
    fs::write(package.join("package.xml"), manifest).unwrap();
    let found = check("");
    assert_eq!(found["found"], true);
    assert!(found["package"].is_null() && found["install"].is_null());

    // Another version is one more package. STM32CubeMX can have it too.
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        command.current_dir(&dir).args(arguments);
        command.env("HOME", &dir).env("USERPROFILE", &dir);
        command.env("BLINKWRIGHT_CONFIG", dir.join("config"));
        command.env("STM32CUBE_F4_ROOT", "").output().unwrap()
    };
    let new = ["new", "own", "--board", "nucleo-f401re-hal"];
    assert!(
        run(&[&new[..], &["--drivers", "1.27.1"]].concat())
            .status
            .success()
    );
    let needs = || {
        let output = run(&["-C", "own", "needs", "--json"]);
        let needs: Value = serde_json::from_slice(&output.stdout).unwrap();
        let mut checks = needs["checks"].as_array().unwrap().iter();
        checks.find(|check| check["name"] == "STM32CubeF4").cloned()
    };
    let missing = needs().unwrap();
    assert_eq!(missing["required_version"], "1.27.1");
    assert!(missing["found"] == false && !missing["setup"].is_null());
    let cubemx = dir.join("STM32Cube/Repository/STM32Cube_FW_F4_V1.27.1");
    fs::create_dir_all(&cubemx).unwrap();
    fs::rename(package.join("Drivers"), cubemx.join("Drivers")).unwrap();
    let manifest = manifest.replace("1.29.0", "1.27.1");
    fs::write(cubemx.join("package.xml"), manifest).unwrap();
    assert_eq!(needs().unwrap()["found"], true);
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
    let db = dir.join("db/mcu/families.xml");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::write(
        dir.join("db/package.xml"),
        r#"<Package><PackDescription Release="DB.6.1.2"/></Package>"#,
    )
    .unwrap();
    fs::write(
        &db,
        r#"<Family>
        <Mcu RPN="STM32TEST01" PackageName="QFN"><Ram>32</Ram></Mcu>
        <Mcu RPN="STM32F401CC" RefName="STM32F401CCUx" PackageName="UFQFPN48"><Flash>512</Flash><Ram>64</Ram></Mcu>
        </Family>"#,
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
    assert_eq!(sources[0]["source_versions"]["STM32CubeMX"], "DB.6.1.2");
    assert_eq!(sources[0]["cube_variants"][0]["ram_kib"], 32);
    assert!(sources[0].get("starter_layout").is_none());
    assert!(sources[0].get("build_starters").is_none());
    let output = cli()
        .args(["chips", "STM32F401CC", "--sources", "--json"])
        .output()
        .unwrap();
    let entries: Value = serde_json::from_slice(&output.stdout).unwrap();
    let cc = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|chip| chip["name"] == "STM32F401CC")
        .unwrap();
    assert_eq!(cc["starter_layout"]["banks"][0]["origin"], 0x0800_0000);
    assert_eq!(cc["starter_layout"]["banks"][0]["length"], 256 * 1024);
    assert_eq!(cc["build_starters"][0]["id"], "stm32f401cc");
    assert!(cc["discrepancies"][0].as_str().unwrap().contains("512 KiB"));
    let output = cli()
        .args(["chips", "STM32F401RE", "--sources", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let recorded: Value = serde_json::from_slice(&output.stdout).unwrap();
    let tested = recorded
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "STM32F401RE")
        .unwrap();
    assert!(
        tested["hardware_evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| {
                evidence["board"] == "NUCLEO-F401RE"
                    && evidence["flash"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|check| check["id"] == "verify" && check["outcome"] == "passed")
            })
    );
    let mut observer = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_chips","arguments":{"text":"stm32test01"}}}"#;
    let mut input = observer.stdin.take().unwrap();
    writeln!(input, "{request}").unwrap();
    let request = r#"{"id":2,"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_chips","arguments":{"text":"STM32F401RE"}}}"#;
    writeln!(input, "{request}").unwrap();
    drop(input);
    let output = observer.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let result = |id| {
        let reply = replies.iter().find(|r| r["id"] == id).unwrap();
        serde_json::from_str::<Value>(reply["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()
    };
    assert_eq!(result(1)["chips"], sources);
    assert_eq!(result(2)["chips"], recorded);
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
    fs::write(folder.join("other.bin"), [1, 9, 3, 4, 5]).unwrap();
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
    let ask = |name: &str, arguments: Value| {
        let mut mcp = cli()
            .args(["mcp", "--allow", "observe"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let request = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}});
        writeln!(mcp.stdin.take().unwrap(), "{request}").unwrap();
        let output = mcp.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        reply["result"].clone()
    };
    let read = |file: &str| {
        ask(
            "read_binary_page",
            serde_json::json!({"file":file,"offset":2}),
        )
    };
    let reply = read("image.bin");
    assert_eq!(
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap(),
        expected
    );
    assert_eq!(read("../private.bin")["isError"], true);
    assert_eq!(read("private.txt")["isError"], true);
    let find = cli()
        .args(["bytes", "image.bin", "--find", "02 03", "--json"])
        .output()
        .unwrap();
    let find: Value = serde_json::from_slice(&find.stdout).unwrap();
    assert_eq!(find["found"], 1);
    let compare = cli()
        .args(["bytes", "image.bin", "--compare", "other.bin", "--json"])
        .output()
        .unwrap();
    let compare: Value = serde_json::from_slice(&compare.stdout).unwrap();
    assert_eq!(compare["differences"][1]["offset"], 4);
    assert!(compare["differences"][1]["before"].is_null());
    let result = |reply: Value| {
        serde_json::from_str::<Value>(reply["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    assert_eq!(
        result(ask(
            "find_binary",
            serde_json::json!({"file":"image.bin","pattern":"02 03"})
        )),
        find
    );
    assert_eq!(
        result(ask(
            "compare_binary_pages",
            serde_json::json!({"before":"image.bin","after":"other.bin"})
        )),
        compare
    );
    assert_eq!(
        ask(
            "find_binary",
            serde_json::json!({"file":"../private.bin","pattern":"05"})
        )["isError"],
        true
    );
    assert_eq!(
        ask(
            "compare_binary_pages",
            serde_json::json!({"before":"image.bin","after":"../private.bin"})
        )["isError"],
        true
    );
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
fn an_stm32_of_any_family_gets_a_project_with_its_drivers() {
    let root = std::env::temp_dir().join(format!("blinkwright-any-hal-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let cli = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        command.current_dir(&root).args(args).output().unwrap()
    };
    let found = cli(&["starters", "--hal", "g071rb", "--json"]);
    let found: Value = serde_json::from_slice(&found.stdout).unwrap();
    assert_eq!(found[0]["id"], "stm32g071rb-hal");
    assert_eq!(found[0]["chip"], "STM32G071RB");
    let none = cli(&["starters", "--hal", "H745"]);
    assert!(!none.status.success());
    assert!(String::from_utf8_lossy(&none.stderr).contains("STM32CubeMX"));
    let made = cli(&[
        "new",
        "first",
        "--board",
        "stm32g071rb-hal",
        "--light",
        "PA5",
    ]);
    assert!(made.status.success(), "{made:?}");
    // A board of ST knows its light.
    assert_eq!(found[1]["id"], "nucleo-g071rb-hal");
    let made = cli(&["new", "nucleo", "--board", "nucleo-g071rb-hal"]);
    assert!(made.status.success(), "{made:?}");
    let main = fs::read_to_string(root.join("nucleo/src/main.c")).unwrap();
    assert!(main.contains("GPIO_PIN_5"), "{main}");

    let mut mcp = Command::new(env!("CARGO_BIN_EXE_blinkwright"))
        .current_dir(&root)
        .args(["mcp", "--allow", "modify"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = mcp.stdin.take().unwrap();
    let calls = [
        ("find_hal_starters", serde_json::json!({"search":"G071RB"})),
        (
            "create_project",
            serde_json::json!({"name":"second","board":"stm32g071rb-hal","options":{"light":"PA5"}}),
        ),
    ];
    for (id, (name, arguments)) in calls.into_iter().enumerate() {
        let request = serde_json::json!({"id":id,"jsonrpc":"2.0","method":"tools/call",
            "params":{"name":name,"arguments":arguments}});
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let output = mcp.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("stm32g071rb-hal"));
    let read = |name: &str, file: &str| fs::read_to_string(root.join(name).join(file)).unwrap();
    let main = read("first", "src/main.c");
    assert!(main.contains("HAL_GPIO_TogglePin(GPIOA"));
    assert_eq!(main, read("second", "src/main.c"));
    assert_eq!(read("first", "memory.ld"), read("second", "memory.ld"));
    fs::remove_dir_all(root).unwrap();
}

/// The engine goes on in the background. Who reads the output of the command
/// must not wait for it, and Windows removes no folder that a program works in.
#[test]
fn the_engine_holds_neither_the_output_nor_the_folder() {
    let root = std::env::temp_dir().join(format!("blinkwright-output-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let folder = project::create_project(&root, "sensor", "stm32f401cc").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
    let begin = std::time::Instant::now();
    let output = command.current_dir(&folder).arg("status").output().unwrap();
    let time = begin.elapsed();
    // Without a client, it ends after 10 seconds.
    assert!(
        time < std::time::Duration::from_secs(8),
        "{time:?}, {output:?}"
    );
    let client = client::Client::connect_existing(&folder, |_| {}).unwrap();
    if cfg!(target_os = "macos") {
        let mut users = Command::new("/usr/sbin/lsof");
        let users = users.args(["-t", "-a", "-d", "cwd"]).arg(&folder).output();
        assert_eq!(String::from_utf8_lossy(&users.unwrap().stdout), "");
    }
    fs::remove_dir_all(root).unwrap();
    client.call(&api::Shutdown {}).unwrap();
}

#[test]
fn selects_existing_cmake_profiles_with_their_firmware_paths() {
    let root =
        std::env::temp_dir().join(format!("blinkwright-select-profile-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let folder = project::create_project(&root, "sensor", "stm32f401cc").unwrap();
    let mut settings = project::Project::load(&folder).unwrap();
    settings.debug.probe = "emulator".into();
    settings.save(&folder).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&folder);
        cmd
    };
    let output = cli().args(["profiles", "--json"]).output().unwrap();
    assert!(output.status.success());
    let profiles: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(profiles[1]["name"], "release");
    assert_eq!(
        profiles[1]["suggested_program"],
        "build/release/firmware.elf"
    );
    let ask = |allow, name, arguments: Value| {
        let mut child = cli()
            .args(["mcp", "--allow", allow])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let req = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}});
        writeln!(child.stdin.take().unwrap(), "{req}").unwrap();
        let output = child.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        reply["result"].clone()
    };
    let listed = ask("observe", "list_build_profiles", serde_json::json!({}));
    assert_eq!(
        serde_json::from_str::<Value>(listed["content"][0]["text"].as_str().unwrap()).unwrap(),
        profiles
    );
    let selection = serde_json::json!({"name":"release","program":"build/release/firmware.elf"});
    let denied = ask("observe", "select_build_profile", selection.clone());
    assert_eq!(denied["isError"], true);
    assert_eq!(project::Project::load(&folder).unwrap(), settings);
    let selected = ask("modify", "select_build_profile", selection);
    assert!(selected["isError"] != true, "{selected}");
    let active = project::Project::load(&folder).unwrap();
    assert_eq!(active.build.program, "build/release/firmware.elf");
    assert!(active.build.command.contains("--preset release"));
    let flash = cli().args(["flash", "--no-build"]).output().unwrap();
    assert!(!flash.status.success());
    assert!(
        String::from_utf8_lossy(&flash.stderr).contains("build the selected profile"),
        "{flash:?}"
    );
    let invalid = cli()
        .args([
            "profiles",
            "--select",
            "debug",
            "--program",
            "build/release/firmware.elf",
        ])
        .output()
        .unwrap();
    assert!(!invalid.status.success());
    assert_eq!(project::Project::load(&folder).unwrap(), active);
    let chosen = cli()
        .args([
            "profiles",
            "--select",
            "debug",
            "--program",
            "build/firmware.elf",
        ])
        .output()
        .unwrap();
    assert!(chosen.status.success(), "{chosen:?}");
    assert_eq!(
        project::Project::load(&folder).unwrap().build.program,
        "build/firmware.elf"
    );
    if let Ok(client) = client::Client::connect_existing(&folder, |_| {}) {
        client.call(&api::Shutdown {}).unwrap();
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
    fs::write(dir.join("blinkwright.toml"), "[target]\nchip='STM32F401RE'").unwrap();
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
    let output = cli()
        .args([
            "preview",
            "memory.ld",
            "--reserve",
            "BOOT",
            "0x08000000",
            "8K",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let reserved = String::from_utf8(output.stdout).unwrap();
    assert!(reserved.contains("BOOT (!a)"));
    assert!(reserved.contains("BOOT exceeds device limits"));
    let output = cli()
        .args(["preview", "memory.ld", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let blocks: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(blocks[1]["kind"], "bank");
    assert_eq!(blocks[1]["bank"]["name"], "FLASH");
    assert_eq!(blocks[1]["assigned"], 0);
    assert_eq!(blocks[1]["gaps"][0]["length"], 512 * 1024);
    assert_eq!(blocks[2]["assigned"], 96 * 1024);
    let example = project::create_project(&dir, "example", "stm32f407vg").unwrap();
    let script = example.join("memory.ld");
    let original = fs::read_to_string(&script).unwrap();
    let proposed = cli()
        .args(["preview", "example/memory.ld", "--heap-stack", "1K", "2K"])
        .output()
        .unwrap();
    assert!(proposed.status.success(), "{proposed:?}");
    let proposed = String::from_utf8(proposed.stdout).unwrap();
    assert!(proposed.contains(".bw_stack (_stack_top - 2048)"));
    let preview = |args: [&str; 3]| {
        let output = cli()
            .args(["preview", "example/memory.ld"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let placed = preview(["--place", "CCMRAM", "RAM"]);
    let split = preview(["--split-ram", "RAM2", "8K"]);
    assert!(placed.contains("> CCMRAM AT > FLASH"));
    assert!(split.contains("RAM2 (rw)"));
    let boot = cli()
        .args(["preview", "example/memory.ld"])
        .args(["--set-aside", "FLASH", "BOOT", "32 KB", "start"])
        .output()
        .unwrap();
    assert!(boot.status.success(), "{boot:?}");
    let boot = String::from_utf8(boot.stdout).unwrap();
    assert!(
        boot.contains("ORIGIN = 0x08008000, LENGTH = 992K"),
        "{boot}"
    );
    let custom = preview(["--section", ".scratch", "CCMRAM"]);
    assert!(custom.contains("KEEP(*(.scratch)) } > CCMRAM"));
    let cmake = example.join("CMakeLists.txt");
    let before = fs::read_to_string(&cmake).unwrap();
    let options = serde_json::json!({"warnings":"strict","includes":["Headers"],"lto":true,
        "nano":true,"gc_sections":true,"hex":false,"export_name":"app"});
    let out = cli()
        .args([
            "preview",
            "example/CMakeLists.txt",
            "--compiler",
            &options.to_string(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let build = String::from_utf8(out.stdout).unwrap();
    assert!(build.contains("-Werror -flto"));
    assert!(build.contains("BYPRODUCTS app.bin") && !build.contains("app.hex"));
    let mut mcp = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let req = serde_json::json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"preview_file","arguments":{"file":"memory.ld","region":{"name":"RAM","origin":"0x20000000","length":"64K"}}}});
    let inspect = serde_json::json!({"id":2,"jsonrpc":"2.0","method":"tools/call","params":{"name":"preview_file","arguments":{"file":"memory.ld"}}});
    let reserve = serde_json::json!({"id":3,"jsonrpc":"2.0","method":"tools/call","params":{"name":"preview_file","arguments":{"file":"memory.ld","reserve":{"name":"BOOT","origin":"0x08000000","length":"8K"}}}});
    let mut input = mcp.stdin.take().unwrap();
    writeln!(input, "{req}").unwrap();
    writeln!(input, "{inspect}").unwrap();
    writeln!(input, "{reserve}").unwrap();
    for (id, args) in [
        (
            8,
            serde_json::json!({"file":"example/memory.ld","section":{"name":".scratch","region":"CCMRAM"}}),
        ),
        (
            9,
            serde_json::json!({"file":"example/CMakeLists.txt","compiler":options}),
        ),
        (
            6,
            serde_json::json!({"file":"example/memory.ld","place":{"data":"CCMRAM","bss":"RAM"}}),
        ),
        (
            7,
            serde_json::json!({"file":"example/memory.ld","split_ram":{"name":"RAM2","length":"8K"}}),
        ),
        (
            10,
            serde_json::json!({"file":"example/memory.ld","set_aside":{"region":"FLASH","name":"BOOT","size":"32 KB","side":"start"}}),
        ),
        (
            4,
            serde_json::json!({"file":"example/memory.ld","heap_stack":{"heap":"1K","stack":"2K"}}),
        ),
        (
            5,
            serde_json::json!({"file":"example/memory.ld","heap_stack":{"heap":"1K","stack":"2K"},"offset":0}),
        ),
    ] {
        writeln!(input,"{}",serde_json::json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{"name":"preview_file","arguments":args}})).unwrap();
    }
    drop(input);
    let output = mcp.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let result = |id| {
        let reply = replies.iter().find(|r| r["id"] == id).unwrap();
        serde_json::from_str::<Value>(reply["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()
    };
    assert_eq!(result(1)["draft"], draft);
    assert_eq!(result(2)["blocks"], blocks);
    assert_eq!(result(3)["draft"], reserved);
    assert_eq!(result(4)["draft"], proposed);
    assert_eq!(result(6)["draft"], placed);
    assert_eq!(result(7)["draft"], split);
    assert_eq!(result(8)["draft"], custom);
    assert_eq!(result(9)["draft"], build);
    assert_eq!(result(10)["draft"], boot);
    assert_eq!(fs::read_to_string(cmake).unwrap(), before);
    assert_eq!(
        replies.iter().find(|r| r["id"] == 5).unwrap()["result"]["isError"],
        true
    );
    assert_eq!(fs::read_to_string(script).unwrap(), original);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn linker_maps_have_matching_previews_and_comparisons() {
    let root = std::env::temp_dir().join(format!("blinkwright-maps-{}", std::process::id()));
    let dir = root.join("project");
    fs::create_dir_all(&dir).unwrap();
    let before = "Memory Configuration\n\nName Origin Length Attributes\nFLASH 0x08000000 0x10000 xr\nRAM 0x20000000 0x1000 xrw\n\nLinker script and memory map\n.text 0x08000000 0x20\n.data 0x20000000 0x10 load address 0x08000020\n.bw_heap 0x20000080 0x80\n.bw_stack 0x20000c00 0x400\n";
    let after = before.replace("0x20000000 0x10 load", "0x20000000 0x20 load");
    fs::write(dir.join("before.map"), before).unwrap();
    fs::write(dir.join("after.map"), &after).unwrap();
    fs::write(root.join("private.map"), &after).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir);
        cmd
    };
    let preview = |args: &[&str]| {
        let output = cli().args(args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let blocks = preview(&["preview", "before.map", "--json"]);
    assert_eq!(blocks[0]["run_bytes"], 32);
    assert_eq!(blocks[1]["heap_bytes"], 128);
    assert_eq!(blocks[1]["stack_bytes"], 1024);
    assert_eq!(blocks[1]["run_bytes"], 1168);
    assert_eq!(blocks[3]["kind"], "map_section");
    assert_eq!(blocks[3]["run_regions"], serde_json::json!(["RAM"]));
    assert_eq!(blocks[3]["load_regions"], serde_json::json!(["FLASH"]));
    let changes = preview(&["preview", "before.map", "--compare", "after.map", "--json"]);
    assert_eq!(changes[0]["kind"], "map_section_change");
    assert_eq!(changes[0]["name"], ".data");
    assert_eq!(changes[0]["size_delta"], 16);
    let mut mcp = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = mcp.stdin.take().unwrap();
    for (id, arguments) in [
        (1, serde_json::json!({"file":"before.map"})),
        (
            2,
            serde_json::json!({"file":"before.map","compare":"after.map"}),
        ),
        (
            3,
            serde_json::json!({"file":"before.map","compare":"../private.map"}),
        ),
        (
            4,
            serde_json::json!({"file":"before.map","offset":1,"limit":2}),
        ),
        (5, serde_json::json!({"file":"before.map","offset":100})),
    ] {
        writeln!(stdin, "{}", serde_json::json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{"name":"preview_file","arguments":arguments}})).unwrap();
    }
    drop(stdin);
    let output = mcp.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let reply = |id| replies.iter().find(|r| r["id"] == id).unwrap();
    let result = |id| {
        serde_json::from_str::<Value>(reply(id)["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()
    };
    assert_eq!(result(1)["blocks"], blocks);
    assert_eq!(result(2)["blocks"], changes);
    assert_eq!(reply(3)["result"]["isError"], true);
    let page = result(4);
    assert_eq!(page["total"], 6);
    assert_eq!(page["offset"], 1);
    assert_eq!(page["next_offset"], 3);
    assert_eq!(page["blocks"], serde_json::json!([blocks[1], blocks[2]]));
    assert_eq!(reply(5)["result"]["isError"], true);
    assert_eq!(fs::read_to_string(dir.join("before.map")).unwrap(), before);
    assert_eq!(fs::read_to_string(dir.join("after.map")).unwrap(), after);
    fs::remove_dir_all(root).unwrap();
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
    let ordered = serde_json::json!([
        {"args": [std::env::current_exe().unwrap(), "first"], "cwd": "generated", "timeout_seconds": 3},
        {"args": [std::env::current_exe().unwrap(), "second"], "on_failure": "continue-stage"}
    ]);
    assert!(
        cli(&dir)
            .args(["hooks", "--after", &ordered.to_string()])
            .output()
            .unwrap()
            .status
            .success()
    );
    let saved = read(&dir);
    assert_eq!(saved["after"][0]["cwd"], "generated");
    assert_eq!(saved["after"][0]["timeout_seconds"], 3);
    assert_eq!(saved["after"][1]["on_failure"], "continue-stage");
    assert_eq!(read(&other)["after"], serde_json::json!([]));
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
    assert_eq!(
        value,
        serde_json::json!({"before":true,"after":true,"before_count":1,"after_count":2})
    );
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

/// Both read what the build left, and neither builds.
fn plan_and_export(folder: &std::path::Path, cli: &dyn Fn() -> Command) {
    let run = |args: &[&str]| cli().args(args).output().unwrap();
    let output = run(&["--json", "build-plan", "main.c"]);
    let plan: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan["steps"][0]["kind"], "build");
    assert_eq!(plan["sources"].as_array().unwrap().len(), 1);
    let call = plan["sources"][0]["command"].as_str().unwrap();
    assert!(call.contains("-mcpu=cortex-m4") && call.contains("main.c"));
    let link = plan["link"].as_str().unwrap();
    assert!(link.contains("--defsym=end=_bss_end") && link.contains("memory.ld"));
    assert!(!link.starts_with(':'));
    assert_eq!(plan["notes"], serde_json::json!([]));
    assert!(!run(&["build-plan", "nothing.c"]).status.success());

    assert!(run(&["export"]).status.success());
    assert!(folder.join("export/size.hex").is_file());
    let output = run(&["export", "a.txt"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains(".hex or .bin"));

    let call = |id: u32, name: &str, arguments: Value| serde_json::json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}});
    let export = |id, files: &str, replace: bool| {
        call(
            id,
            "export_firmware",
            serde_json::json!({"files":[files],"replace":replace}),
        )
    };
    #[cfg(unix)]
    std::os::unix::fs::symlink(std::env::temp_dir(), folder.join("outside")).unwrap();
    let mut mcp = cli()
        .args(["mcp", "--allow", "modify"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = mcp.stdin.take().unwrap();
    for request in [
        export(1, "export/new/a.bin", false),
        export(2, "export/size.hex", false),
        export(3, "export/size.hex", true),
        export(4, "../a.hex", false),
        export(5, "outside/a.hex", false),
        call(6, "build_plan", serde_json::json!({})),
    ] {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let output = mcp.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let failed = |id: u32| {
        let reply = replies.iter().find(|reply| reply["id"] == id).unwrap();
        reply["result"]["isError"] == true
    };
    // One request runs after the other only for one file, so look at each alone.
    assert!(!failed(1) && folder.join("export/new/a.bin").is_file());
    assert!(failed(2) && !failed(3) && failed(4) && !failed(6));
    if cfg!(unix) {
        assert!(failed(5));
    }
}

#[test]
fn firmware_size_agrees_between_command_line_and_assistant() {
    let Some(cmake) = tools::find(tools::Tool::Cmake, None) else {
        return eprintln!("skipped: CMake is missing");
    };
    if [tools::Tool::Ninja, tools::Tool::Compiler]
        .into_iter()
        .any(|tool| tools::find(tool, None).is_none())
    {
        return eprintln!("skipped: Ninja or the Arm compiler is missing");
    }
    let dir = std::env::temp_dir().join(format!("blinkwright-size-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let folder = project::create_project(&dir, "size", "stm32f401cc").unwrap();
    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        command.current_dir(&folder);
        command
    };
    let missing = cli().arg("size").output().unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Build the project first"));
    for args in [
        &["--preset", "debug"][..],
        &["--build", "--preset", "debug"],
    ] {
        let output = Command::new(&cmake)
            .current_dir(&folder)
            .env("PATH", tools::search_path_for_builds(None))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let output = cli()
        .args(["size", "--json", "--top", "1"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["regions"][0]["name"], "FLASH");
    assert_eq!(report["symbols"][0]["name"], "vectors");
    assert_eq!(report["symbols"].as_array().unwrap().len(), 1);
    let text = cli().arg("size").output().unwrap();
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.contains("FLASH") && text.contains("src/startup.c"),
        "{text}"
    );

    let output = cli().args(["size", "--stack", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stack: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stack["entries"][0]["kind"], "start");
    let text = cli().args(["size", "--stack"]).output().unwrap();
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("start of the program"), "{text}");

    plan_and_export(&folder, &cli);

    let mut mcp = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = mcp.stdin.take().unwrap();
    for (id, arguments) in [
        (1, serde_json::json!({"limit":1})),
        (2, serde_json::json!({"file":"../other.elf"})),
        (3, serde_json::json!({"limit":0})),
    ] {
        let call = serde_json::json!({"id":id,"jsonrpc":"2.0","method":"tools/call","params":{"name":"firmware_size","arguments":arguments}});
        writeln!(input, "{call}").unwrap();
    }
    let call = serde_json::json!({"id":4,"jsonrpc":"2.0","method":"tools/call","params":{"name":"stack_by_call_path","arguments":{}}});
    writeln!(input, "{call}").unwrap();
    drop(input);
    let output = mcp.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let reply = |id| &replies.iter().find(|r| r["id"] == id).unwrap()["result"];
    let same: Value =
        serde_json::from_str(reply(1)["content"][0]["text"].as_str().unwrap()).unwrap();
    for key in ["flash", "ram", "regions", "files", "symbols"] {
        assert_eq!(same[key], report[key], "{key}");
    }
    assert!(same["total_symbols"].as_u64().unwrap() > 1);
    let same: Value =
        serde_json::from_str(reply(4)["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(same["entries"][0], stack["entries"][0]);
    assert_eq!(reply(2)["isError"], true);
    assert_eq!(reply(3)["isError"], true);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn offers_the_pico_sdk() {
    let dir = std::env::temp_dir().join(format!("blinkwright-sdk-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let check = || {
        let output = Command::new(env!("CARGO_BIN_EXE_blinkwright"))
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("USERPROFILE", &dir)
            .env("BLINKWRIGHT_CONFIG", dir.join("config"))
            .env_remove("PICO_SDK_PATH")
            .args(["starters", "--board", "pico2", "--json"])
            .output()
            .unwrap();
        let checks: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        let mut checks = checks.into_iter();
        checks.find(|check| check["name"] == "Pico SDK").unwrap()
    };
    let missing = check();
    assert_eq!(missing["install"], "blinkwright install pico-sdk");
    assert_eq!(missing["package"]["id"], "pico-sdk-2.3.1");
    let sdk = dir.join("config/tools/pico-sdk-2.3.1");
    fs::create_dir_all(&sdk).unwrap();
    fs::write(sdk.join("pico_sdk_init.cmake"), "").unwrap();
    let found = check();
    assert!(found["found"] == true && found["package"].is_null());
    fs::remove_dir_all(dir).unwrap();
}

/// Needs the SDK of the Pico, a compiler, CMake and Ninja.
#[test]
fn builds_a_program_for_the_pico() {
    let needed = [
        tools::Tool::Compiler,
        tools::Tool::Cmake,
        tools::Tool::Ninja,
        tools::Tool::PicoTools,
    ];
    if tools::pico_sdk().is_none() || needed.iter().any(|tool| tools::find(*tool, None).is_none()) {
        eprintln!("skipped: the Pico SDK or its tools are not installed");
        return;
    }
    let root = std::env::temp_dir().join(format!("blinkwright-pico-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    for (board, core) in [("pico", "RP2040_M0_0"), ("pico2", "RP2350A_M33_0")] {
        let folder = project::create_project(&root, &format!("blink-{board}"), board).unwrap();
        let run = |arguments: &[&str]| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
            let output = command.current_dir(&folder).args(arguments).output();
            let output = output.unwrap();
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            assert!(output.status.success(), "{arguments:?}: {text}");
            text
        };
        run(&["build"]);
        let program = folder.join(format!("build/blink-{board}"));
        assert!(program.with_extension("uf2").is_file());
        let size: Value = serde_json::from_str(&run(&["size", "--json"])).unwrap();
        assert_eq!(size["regions"][0]["name"], "FLASH");
        let project = project::Project::load(&folder).unwrap();
        assert_eq!(project.chip(&folder), core);
        assert!(run(&["peripheral", "find", "GPIO_OUT"]).contains("SIO.GPIO_OUT"));
        let boards = run(&["boards", "pico2_w"]);
        assert!(boards.contains("RP2350A"), "{boards}");
        // It may have ended by itself: it does so after 10 seconds without a client.
        if let Ok(client) = client::Client::connect_existing(&folder, |_| {}) {
            client.call(&api::Shutdown {}).unwrap();
        }
    }
    fs::remove_dir_all(root).ok();
}

/// Some systems have only one that is too old, such as 2.14 of Strawberry Perl.
fn cppcheck_knows_misra() -> bool {
    let version = |program| {
        let output = Command::new(program).arg("--version").output();
        let text = String::from_utf8(output.ok()?.stdout).ok()?;
        let mut parts = text.split_whitespace().last()?.split('.');
        let mut number = || parts.next()?.parse::<u32>().ok();
        Some((number()?, number()?))
    };
    tools::cppcheck().and_then(version) >= Some((2, 18))
}

/// With the real Cppcheck. Skipped on computers without it.
#[test]
fn checks_only_the_misra_rules_that_the_project_wants() {
    if !cppcheck_knows_misra() {
        eprintln!("skipped: Cppcheck is not installed or too old");
        return;
    }
    let root = std::env::temp_dir().join(format!("blinkwright-misra-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let folder = project::create_project(&root, "rules", "stm32f401cc").unwrap();
    let (build, main) = (folder.join("build"), folder.join("src/main.c"));
    fs::create_dir_all(&build).unwrap();
    fs::write(build.join("CMakeCache.txt"), "").unwrap();
    // An octal number, a variable without a value, and a reserved name.
    let text = "#define __FOO 1\nstatic int a = 010;\nint f(void) { int x; return x + a; }\n\
        void g(void) { __asm volatile(\"dsb\"); }\n";
    fs::write(&main, text).unwrap();
    let calls = serde_json::json!([{"directory": build, "file": main, "command": "cc -c main.c"}]);
    fs::write(build.join("compile_commands.json"), calls.to_string()).unwrap();
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        let output = command.current_dir(&folder).args(arguments).output();
        let output = output.unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (text, String::from_utf8_lossy(&output.stderr).into_owned())
    };
    // The numbers of the rules, and the names that allow them in a comment.
    let found = |report: &Value| {
        let findings = report["findings"].as_array().unwrap().iter();
        let found = findings.map(|finding| {
            let message = finding["message"].as_str().unwrap();
            let number = message.split(' ').nth(1).unwrap().to_owned();
            (number, finding["rules"][0].as_str().unwrap().to_owned())
        });
        found.collect::<Vec<_>>()
    };
    let check = || found(&serde_json::from_str(&run(&["analyze", "--misra", "--json"]).0).unwrap());
    let has = |found: &[(String, String)], number: &str, name: &str| {
        found
            .iter()
            .any(|(a, b)| (a.as_str(), b.as_str()) == (number, name))
    };
    // Nobody gets MISRA C without asking for it.
    assert!(run(&["analyze", "--misra"]).1.contains("misra --check on"));
    assert!(
        run(&["misra", "--off", "7.1"])
            .1
            .contains("off in this project")
    );
    assert!(run(&["misra", "--check", "on"]).0.contains("38 of 157"));
    let few = check();
    assert!(has(&few, "7.1", "misra-c2012-7.1") && !has(&few, "20.15", "misra-c2012-21.1"));
    run(&["misra", "--profile", "all"]);
    let all = check();
    assert!(has(&all, "7.1", "misra-c2012-7.1"), "{all:?}");
    assert!(has(&all, "9.1", "uninitvar"), "{all:?}");
    assert!(has(&all, "20.15", "misra-c2012-21.1"), "{all:?}");
    // Assembly is no call of an unknown function.
    assert!(!all.iter().any(|(number, _)| number == "17.3"), "{all:?}");

    let (text, _) = run(&["misra", "--off", "7.1", "9.1"]);
    assert!(text.contains("off 7.1 "), "{text}");
    let some = check();
    assert_eq!(some.len(), all.len() - 2, "{some:?}");
    let (_, error) = run(&["misra", "--off", "99.1"]);
    assert!(error.contains("99.1"), "{error}");
    let (_, error) = run(&["misra", "--edition", "1998"]);
    assert!(error.contains("2012, 2023 or 2025"), "{error}");
    assert_eq!(check(), some);

    // An assistant sees and changes the same choice.
    let ask = |name: &str, arguments: Value| {
        let mut server = Command::new(env!("CARGO_BIN_EXE_blinkwright"))
            .args(["mcp", "--allow", "modify"])
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let call = serde_json::json!({"id": 1, "jsonrpc": "2.0", "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(server.stdin.take().unwrap(), "{call}").unwrap();
        let output = server.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        let content = reply["result"]["content"][0]["text"].as_str().unwrap();
        serde_json::from_str::<Value>(content).unwrap_or_else(|_| panic!("{reply}"))
    };
    let rules = ask("misra_rules", serde_json::json!({}));
    let octal = |rules: &Value| {
        let mut rules = rules["rules"].as_array().unwrap().iter();
        rules.find(|rule| rule["number"] == "7.1").unwrap()["on"] == true
    };
    assert!(!octal(&rules));
    let change = serde_json::json!({"edition": "2012", "on": ["7.1", "9.1"]});
    let rules = ask("choose_misra_rules", change);
    assert!(octal(&rules) && rules["edition"] == "2012");
    let report = ask(
        "analyze_code",
        serde_json::json!({"misra": true, "limit": 100}),
    );
    let old = found(&report);
    assert!(has(&old, "7.1", "misra-c2012-7.1"), "{old:?}");
    assert!(has(&old, "21.1", "misra-c2012-21.1"), "{old:?}");
    if let Ok(client) = client::Client::connect_existing(&folder, |_| {}) {
        client.call(&api::Shutdown {}).unwrap();
    }
    fs::remove_dir_all(root).ok();
}

/// Needs clang-tidy, a compiler, CMake and Ninja.
#[test]
fn analysis_agrees_between_command_line_and_assistant() {
    let needed = [
        tools::Tool::Compiler,
        tools::Tool::Cmake,
        tools::Tool::Ninja,
    ];
    if tools::clang_tidy(None).is_none()
        || needed.iter().any(|tool| tools::find(*tool, None).is_none())
    {
        eprintln!("skipped: clang-tidy or the tools for a build are not installed");
        return;
    }
    let root = std::env::temp_dir().join(format!("blinkwright-analyze-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let folder = project::create_project(&root, "mistakes", "stm32f401cc").unwrap();
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        let output = command.current_dir(&folder).args(arguments).output();
        let output = output.unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.success(), text, error)
    };
    let (success, _, error) = run(&["analyze"]);
    assert!(
        !success && error.contains("Build the project once"),
        "{error}"
    );

    let main = folder.join("src/main.c");
    let source = fs::read_to_string(&main).unwrap();
    let mistake =
        "#include <stdint.h>\nint32_t get(const int32_t *p)\n{\n    return p == 0 ? *p : 1;\n}\n";
    fs::write(&main, format!("{mistake}{source}")).unwrap();
    assert!(run(&["build"]).0);
    let (success, text, _) = run(&["analyze", "--json"]);
    assert!(!success, "there is a finding");
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["unread"], serde_json::json!([]), "{text}");
    let [finding] = &report["findings"].as_array().unwrap()[..] else {
        panic!("{text}");
    };
    assert_eq!(finding["file"], "src/main.c");
    assert_eq!(finding["line"], 4);
    assert_eq!(finding["rules"][0], "clang-analyzer-core.NullDereference");

    let call = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"analyze_code","arguments":{"files":["src/main.c"]}}}"#;
    let mut server = Command::new(env!("CARGO_BIN_EXE_blinkwright"))
        .args(["mcp", "--allow", "control"])
        .current_dir(&folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(server.stdin.take().unwrap(), "{call}").unwrap();
    let output = server.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = reply["result"]["content"][0]["text"].as_str().unwrap();
    let content: Value = serde_json::from_str(content).unwrap();
    assert_eq!(content["findings"], report["findings"], "{reply}");

    // The rules of the project replace those of Blinkwright.
    fs::write(
        folder.join(".clang-tidy"),
        "Checks: '-*,misc-unused-parameters'\n",
    )
    .unwrap();
    let (success, text, _) = run(&["analyze"]);
    assert!(success && text.contains("Nothing found"), "{text}");
    // It may have ended by itself: it does so after 10 seconds without a client.
    if let Ok(client) = client::Client::connect_existing(&folder, |_| {}) {
        client.call(&api::Shutdown {}).unwrap();
    }
    fs::remove_dir_all(root).ok();
}

#[test]
fn keeps_zephyr_profiles_side_by_side() {
    let root = std::env::temp_dir().join(format!("blinkwright-profiles-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let folder = dunce::canonicalize(&root).unwrap();
    let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    write("CMakeLists.txt", "find_package(Zephyr)\n");
    write("prj.conf", "");
    write(
        "blinkwright.toml",
        "[target]\nboard = \"nrf52840dk/nrf52840\"\n",
    );
    let run = |words: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        let output = command.current_dir(&folder).args(words).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.success(), text)
    };
    let list = || -> Vec<api::BuildProfile> {
        serde_json::from_str(&run(&["profiles", "--json"]).1).unwrap()
    };
    assert!(run(&["profiles", "add", "release", "--kind", "release"]).0);
    let board = "nrf54l15dk/nrf54l15/cpuapp";
    assert!(run(&["profiles", "add", "other", "--board", board]).0);
    assert!(!run(&["profiles", "add", "other"]).0);
    assert!(run(&["profiles", "use", "other"]).0);
    let all = list();
    let about = all
        .iter()
        .map(|one| (&*one.name, one.is_chosen, &*one.board));
    let kit = "nrf52840dk/nrf52840";
    let wanted = [
        ("standard", false, kit),
        ("release", false, kit),
        ("other", true, board),
    ];
    assert_eq!(about.collect::<Vec<_>>(), wanted);
    assert!(
        all[2]
            .command
            .contains("-d build-other -b nrf54l15dk/nrf54l15/cpuapp")
    );

    // The program of one profile is never taken for that of another one.
    fs::create_dir_all(folder.join("build/zephyr")).unwrap();
    write("build/zephyr/zephyr.elf", "");
    let status = |text: &str| run(&["status"]).1.contains(text);
    assert!(!status("zephyr.elf"));
    assert!(run(&["profiles", "use", "standard"]).0);
    assert!(list()[0].suggested_program.is_some() && list()[2].suggested_program.is_none());

    write("other.conf", "CONFIG_LOG=y\n");
    let (is_done, text) = run(&["profiles", "remove", "other"]);
    assert!(is_done && text.contains("other.conf"), "{text}");
    assert!(run(&["profiles", "remove", "release"]).0);
    assert!(folder.join("other.conf").is_file() && !folder.join("release.conf").exists());
    assert_eq!(list().len(), 1);
    // It may have ended by itself: it does so after 10 seconds without a client.
    if let Ok(client) = client::Client::connect_existing(&folder, |_| {}) {
        client.call(&api::Shutdown {}).unwrap();
    }
    fs::remove_dir_all(root).ok();
}

#[cfg(unix)]
#[test]
fn locks_a_project_without_changing_legacy_builds() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("blinkwright-lock-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let config = dir.join("config");
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir).env("BLINKWRIGHT_CONFIG", &config);
        cmd
    };
    let run = |args: &[&str], success| {
        let output = cli().args(args).output().unwrap();
        assert_eq!(output.status.success(), success, "{args:?} {output:?}");
    };
    let install = |version: &str| {
        let bin = config.join(format!("tools/arm-gnu-{version}/bin"));
        fs::create_dir_all(&bin).unwrap();
        let gcc = bin.join("arm-none-eabi-gcc");
        fs::write(&gcc, format!("#!/bin/sh\necho {version}.0\n")).unwrap();
        fs::set_permissions(&gcc, fs::Permissions::from_mode(0o755)).unwrap();
    };
    fs::write(dir.join("Makefile"), "CC = arm-none-eabi-gcc\n").unwrap();
    fs::write(
        dir.join("blinkwright.toml"),
        "[build]\ncommand = \"arm-none-eabi-gcc > selected.txt\"\n",
    )
    .unwrap();
    let selected = dir.join("selected.txt");
    install("1.0");
    run(&["lock", "save"], true);
    run(&["lock", "save"], false);
    run(&["lock", "cache"], true);
    install("2.0");
    let mut observer = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"check_build_lock","arguments":{}}}"#;
    writeln!(observer.stdin.take().unwrap(), "{request}").unwrap();
    let output = observer.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = reply["result"]["content"][0]["text"].as_str().unwrap();
    let report: Value = serde_json::from_str(content).unwrap();
    assert_eq!(report["lock"]["tools"][0]["version"], "1.0.0");
    run(&["build"], true);
    assert_eq!(fs::read_to_string(&selected).unwrap().trim(), "1.0.0");
    run(&["lock", "pause"], true);
    run(&["lock", "save"], false);
    run(&["build"], true);
    assert_eq!(fs::read_to_string(&selected).unwrap().trim(), "2.0.0");
    run(&["lock", "resume"], true);
    fs::remove_dir_all(config.join("tools/arm-gnu-1.0")).unwrap();
    fs::remove_file(&selected).unwrap();
    run(&["build"], false);
    assert!(!selected.exists());
    run(&["lock", "restore"], true);
    run(&["build"], true);
    assert_eq!(fs::read_to_string(&selected).unwrap().trim(), "1.0.0");
    fs::remove_file(&selected).unwrap();
    fs::write(dir.join("blinkwright.lock"), "format = 999").unwrap();
    run(&["build"], false);
    assert!(!selected.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_and_mcp_share_a_read_only_archive_catalog() {
    let dir = std::env::temp_dir().join(format!("blinkwright-archive-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        cmd.current_dir(&dir)
            .env("BLINKWRIGHT_CONFIG", dir.join("settings"));
        cmd
    };
    let output = cli().args(["archives", "--json"]).output().unwrap();
    assert!(output.status.success());
    let list: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(list["format"], 1);
    let id = list["packages"][0]["id"].as_str().unwrap();
    for action in ["check", "install"] {
        let output = cli().args(["archives", action, id, "."]).output().unwrap();
        assert!(!output.status.success());
    }
    let mut observer = cli()
        .args(["mcp", "--allow", "observe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = r#"{"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_offline_archives","arguments":{}}}"#;
    writeln!(observer.stdin.take().unwrap(), "{request}").unwrap();
    let output = observer.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let content = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(content).unwrap(), list);
    assert_eq!(dir.read_dir().unwrap().count(), 0);
    fs::remove_dir(dir).unwrap();
}
