//! A project in a temporary folder, with the demo program on the emulated chip.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub struct Project(pub PathBuf);

impl Project {
    /// `None` without QEMU or without a build of the demo.
    pub fn new(name: &str) -> Option<Self> {
        let program = demo().join("build/motor-control.elf");
        if tools::find(tools::Tool::Emulator, None).is_none() || !program.is_file() {
            eprintln!("skipped: QEMU or the demo program is missing");
            return None;
        }
        let folder = env::temp_dir().join(format!("blinkwright-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let project = Self(folder);
        project.text(&["init", "--chip", "STM32F407VG", "--probe", "emulator"]);
        let mut file = project::Project::load(&project.0).unwrap();
        file.build.program = program.to_str().unwrap().into();
        file.save(&project.0).unwrap();
        Some(project)
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
        command
            .current_dir(&self.0)
            // The tools that Blinkwright installed are not in the empty settings.
            .env("PATH", tools::search_path_for_builds(None))
            .env("BLINKWRIGHT_CONFIG", self.0.join("config"));
        command
    }

    pub fn run(&self, arguments: &[&str]) -> Output {
        self.command().args(arguments).output().unwrap()
    }

    #[track_caller]
    pub fn text(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        // With breakpoints, the engine would wait for another command.
        self.run(&["break", "clear"]);
        self.run(&["detach"]);
        fs::remove_dir_all(&self.0).ok();
    }
}

pub fn demo() -> PathBuf {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/demo");
    dunce::canonicalize(demo).unwrap()
}

/// The place of the first line of `main.c` that contains a text.
pub fn line_with(text: &str) -> (PathBuf, usize) {
    let source = demo().join("src").join("main.c");
    let code = fs::read_to_string(&source).unwrap();
    let line = code.lines().position(|line| line.contains(text)).unwrap();
    (source, line + 1)
}
