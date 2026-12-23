//! Uses the real program on the emulated chip, as a script would.

mod common;

use common::{Project, line_with};

#[test]
fn tests_a_board() {
    let Some(project) = Project::new("board") else {
        return;
    };
    let (source, line) = line_with("motor_step(&motor");
    let place = format!("{}:{line}", source.display());
    project.text(&["break", "add", &place]);
    let json = project.text(&["test-board", "--no-build", "--json"]);
    let result: serde_json::Value = serde_json::from_str(&json).unwrap();
    let passed = result["passed"].as_array().unwrap();
    // Without ST's files the option bytes are skipped.
    let options = usize::from(!tools::option_byte_files().is_empty());
    assert_eq!(passed.len(), 14 + options, "{json}");
    // The emulator does not stop at a crash by itself.
    assert!(passed.contains(&"fault".into()), "{json}");
    assert!(result["failed"].is_null(), "{json}");
    // The breakpoints of the user are there again.
    assert!(project.text(&["break", "list"]).contains(&place));
    // With breakpoints, the engine would wait longer for another command.
    project.text(&["break", "clear"]);
}

#[test]
fn debugs_from_the_command_line() {
    let Some(project) = Project::new("cli") else {
        return;
    };

    // Each command is a process of its own, and the engine keeps the session.
    let (source, line) = line_with("motor_step(&motor");
    let place = format!("{}:{line}", source.display());
    assert!(project.text(&["break", "add", &place]).contains("ready"));
    assert!(
        project
            .text(&["debug", "--no-build"])
            .contains("Ready to run in main")
    );
    assert!(project.text(&["run", "--wait"]).contains(&place));
    assert!(project.text(&["stack"]).contains("Reset_Handler"));
    assert_eq!(
        project.text(&["set", "ticks_ms", "777"]),
        "ticks_ms = 777\n"
    );
    let json = project.text(&["get", "ticks_ms", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json[0]["number"], 777.0);

    let set = project.text(&["break", "add", &place, "--if", "now > 800", "--skip", "2"]);
    assert!(set.contains("ready, if now > 800, passes 2 times"), "{set}");
    project.text(&["break", "data", "ticks_ms", "--if", "ticks_ms == 790"]);
    let stop = project.text(&["run", "--wait"]);
    assert!(stop.contains("ticks_ms changed from 789 to 790"), "{stop}");
    let left = project.text(&["break", "remove", "ticks_ms"]);
    assert!(!left.contains("ticks_ms"), "{left}");
    project.text(&["break", "add", &place, "--print", "now is {now}"]);
    project.text(&["run"]);
    let log = project.text(&["log", "--seconds", "0.3"]);
    assert!(log.contains(" now is "), "{log}");

    project.text(&["break", "clear"]);
    project.text(&["halt"]);
    let code = project.text(&["assembly", "main"]);
    assert!(
        code.contains("board_init();") && code.contains("bl "),
        "{code}"
    );
    project.text(&["stack", "--measure"]);
    let compared = project.text(&["memory", "compare"]);
    assert!(compared.contains("bytes are equal"), "{compared}");
    let found = project.text(&["memory", "find", "&ticks_ms", "64", "00"]);
    assert!(found.starts_with("0x200"), "{found}");
    project.text(&["run"]);
    let stack = project.text(&["stack", "--use"]);
    assert!(stack.contains("since the measurement"), "{stack}");
    let table = project.text(&["watch", "ticks_ms", "--rate", "50", "--seconds", "0.5"]);
    let mut lines = table.lines();
    assert_eq!(lines.next(), Some("time,ticks_ms"));
    let values: Vec<f64> = lines
        .map(|line| line.split_once(',').unwrap().1.parse().unwrap())
        .collect();
    assert!(values.len() > 5 && values.is_sorted(), "{table}");

    let wrong = project.run(&["get", "nothing"]);
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("no variable"));
}

#[cfg(unix)]
#[test]
fn discovery_does_not_block_the_engine() {
    use std::{
        fs,
        os::unix::fs::PermissionsExt as _,
        process::Stdio,
        time::{Duration, Instant},
    };

    let Some(project) = Project::new("west") else {
        return;
    };
    for folder in [".west", "zephyr", ".venv/bin"] {
        fs::create_dir_all(project.0.join(folder)).unwrap();
    }
    fs::write(project.0.join(".west/config"), "").unwrap();
    fs::write(project.0.join("zephyr/VERSION"), "").unwrap();
    let west = project.0.join(".venv/bin/west");
    fs::write(
        &west,
        r#"#!/bin/sh
touch started
i=0
while test ! -f resume; do
    i=$((i + 1))
    test "$i" -lt 100 || exit 1
    sleep 0.1
done
echo 'testboard|A test board|cpu'
"#,
    )
    .unwrap();
    fs::set_permissions(&west, fs::Permissions::from_mode(0o700)).unwrap();
    let mut listing = project
        .command()
        .env("ZEPHYR_TOOLCHAIN_VARIANT", "gnuarmemb")
        .arg("boards")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !project.0.join("started").exists() {
        assert!(listing.try_wait().unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
    project.text(&["status"]);
    let second = project
        .command()
        .env("ZEPHYR_TOOLCHAIN_VARIANT", "gnuarmemb")
        .arg("boards")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    fs::write(project.0.join("resume"), "").unwrap();
    let output = listing.wait_with_output().unwrap();
    // The second request waits for a search of its own.
    let second = second.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&second.stdout).contains("testboard"));
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("testboard"));
    assert!(project.text(&["boards"]).contains("testboard"));
}
