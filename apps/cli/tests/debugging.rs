//! Uses the real program on the emulated chip, as a script would.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn run(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_blinkwright"))
            .args(arguments)
            .current_dir(&self.0)
            .env("BLINKWRIGHT_CONFIG", self.0.join("config"))
            .output()
            .unwrap()
    }

    #[track_caller]
    fn text(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        self.run(&["detach"]);
        fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn debugs_from_the_command_line() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/demo");
    let demo = demo.canonicalize().unwrap();
    let program = demo.join("build/motor-control.elf");
    if tools::find(tools::Tool::Emulator, None).is_none() || !program.is_file() {
        eprintln!("skipped: QEMU or the demo program is missing");
        return;
    }
    let folder = env::temp_dir().join(format!("blinkwright-cli-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let project = Project(folder);
    project.text(&["init", "--chip", "STM32F407VG", "--probe", "emulator"]);
    let mut file = project::Project::load(&project.0).unwrap();
    file.build.program = program.to_str().unwrap().into();
    file.save(&project.0).unwrap();

    // Each command is a process of its own, and the engine keeps the session.
    let source = demo.join("src/main.c");
    let code = fs::read_to_string(&source).unwrap();
    let line = code.lines().position(|l| l.contains("motor_step(&motor"));
    let place = format!("{}:{}", source.display(), line.unwrap() + 1);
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
    project.text(&["run"]);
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
