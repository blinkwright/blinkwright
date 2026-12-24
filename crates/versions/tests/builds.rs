//! Real repositories with small programs made by hand. Each test runs in its
//! own process, so that the settings of the user do not matter.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use versions::{Journal, Recorder, Started};

const INSIDE: &str = "BLINKWRIGHT_VERSIONS_TEST";

fn isolated(author: bool, test: impl FnOnce(&Path)) {
    let name = std::thread::current().name().unwrap().to_owned();
    if let Some(folder) = std::env::var_os(INSIDE) {
        test(Path::new(&folder));
        return;
    }
    let folder = format!("blinkwright-versions-{name}-{}", std::process::id());
    let folder = std::env::temp_dir().join(folder);
    fs::remove_dir_all(&folder).ok();
    fs::create_dir_all(folder.join("project/build")).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    let author = if author {
        "[user]\nname=Test\nemail=test@example.com\n"
    } else {
        ""
    };
    let settings = format!("{author}[init]\ndefaultBranch=main\n");
    fs::write(folder.join("settings"), settings).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([&name, "--exact", "--nocapture"])
        .env(INSIDE, &folder)
        .env("HOME", &folder)
        .env("BLINKWRIGHT_CONFIG", folder.join("config"))
        .env("GIT_CONFIG_GLOBAL", folder.join("settings"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    fs::remove_dir_all(&folder).ok();
    let ran = String::from_utf8_lossy(&output.stdout).contains("1 passed");
    assert!(
        output.status.success() && ran,
        "{}\n{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An ELF file for Arm with this code at the start of the flash.
fn elf(code: &[u8]) -> Vec<u8> {
    let names = b"\0.text\0.shstrtab\0";
    let start = 84;
    let names_at = start + code.len() as u32;
    let sections_at = names_at + names.len() as u32;
    let mut file = b"\x7fELF\x01\x01\x01\0\0\0\0\0\0\0\0\0".to_vec();
    let half = |file: &mut Vec<u8>, values: &[u16]| {
        file.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    let word = |file: &mut Vec<u8>, values: &[u32]| {
        file.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    let (address, size) = (0x0800_0000, code.len() as u32);
    half(&mut file, &[2, 40]);
    word(&mut file, &[1, address, 52, sections_at, 0x0500_0000]);
    half(&mut file, &[52, 32, 1, 40, 3, 2]);
    word(&mut file, &[1, start, address, address, size, size, 5, 4]);
    file.extend(code);
    file.extend(names);
    word(&mut file, &[0; 10]);
    word(&mut file, &[1, 1, 6, address, start, size, 0, 0, 4, 0]);
    let length = names.len() as u32;
    word(&mut file, &[7, 3, 0, 0, names_at, length, 0, 0, 1, 0]);
    file
}

struct Firmware(PathBuf);

impl Firmware {
    fn new(folder: &Path) -> Self {
        let this = Self(folder.join("project"));
        this.write("main.c", "one\n");
        this.write(
            "blinkwright.toml",
            "[target]\nchip = \"STM32F407VG\"\n[build]\nprogram = \"build/a.elf\"\n",
        );
        assert_eq!(versions::start(&this.0, true).unwrap(), Started::Complete);
        this
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new(git::program().unwrap())
            .current_dir(&self.0)
            .args(arguments)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "."]);
        self.git(&["commit", "-qm", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// Pretends to compile a program of this size.
    fn build(&self, size: usize) {
        let recorder = Recorder::start(&self.0);
        self.compile(size);
        recorder.finish(&self.0.join("build/a.elf")).unwrap();
    }

    fn compile(&self, size: usize) {
        let code: Vec<u8> = (0..size).map(|n| n as u8).collect();
        fs::write(self.0.join("build/a.elf"), elf(&code)).unwrap();
    }

    /// Bytes of flash more than in the build of this commit.
    fn cost(&self) -> Option<(String, i64)> {
        let report = project::size::for_project(&self.0).unwrap();
        let cost = versions::cost(&self.0, &report).unwrap()?;
        Some((cost.subject, cost.flash))
    }

    fn origin(&self) -> String {
        let journal = Journal::load(&self.0);
        let build = journal.of_program(&self.0.join("build/a.elf")).unwrap();
        let origin = versions::origin(&self.0, build, true);
        let id = origin.commit.as_ref().map(|c| c.id[..8].to_owned());
        versions::describe(&origin).replace(&id.unwrap_or_default(), "ID")
    }
}

#[test]
fn compares_with_the_last_commit_that_was_built() {
    isolated(true, |folder| {
        let firmware = Firmware::new(folder);
        firmware.build(100);
        // The first commit has nothing before it.
        assert_eq!(firmware.cost(), None);
        firmware.write("main.c", "two\n");
        firmware.build(120);
        assert_eq!(firmware.cost(), Some(("Start the project".into(), 20)));
        assert_eq!(
            firmware.origin(),
            "Built from commit ID, “Start the project”, with changes in 1 file."
        );
        // Another build of the same changes still compares with the commit.
        firmware.write("main.c", "three\n");
        firmware.build(90);
        assert_eq!(firmware.cost(), Some(("Start the project".into(), -10)));
        // Committed after the build: nothing has to be built again.
        firmware.commit("Smaller");
        assert_eq!(firmware.origin(), "Built from commit ID, “Smaller”.");
        assert_eq!(firmware.cost(), Some(("Start the project".into(), -10)));
        firmware.write("main.c", "four\n");
        firmware.build(95);
        assert_eq!(firmware.cost(), Some(("Smaller".into(), 5)));
        // A commit without a build is passed over.
        firmware.commit("Four");
        firmware.write("main.c", "five\n");
        firmware.commit("Five");
        firmware.write("main.c", "six\n");
        firmware.build(97);
        assert_eq!(firmware.cost(), Some(("Four".into(), 2)));
    });
}

#[test]
fn new_files_are_no_changes_until_they_are_committed() {
    isolated(true, |folder| {
        let firmware = Firmware::new(folder);
        firmware.write("notes.txt", "later\n");
        firmware.build(10);
        assert_eq!(
            firmware.origin(),
            "Built from commit ID, “Start the project”."
        );
        // The build needs the new file, and is the one of the next commit.
        firmware.write("main.c", "uses driver\n");
        firmware.write("driver.c", "driver\n");
        firmware.build(20);
        firmware.commit("Driver");
        assert_eq!(firmware.origin(), "Built from commit ID, “Driver”.");
        // Not if something else was committed.
        firmware.write("main.c", "again\n");
        firmware.build(30);
        firmware.write("main.c", "different\n");
        firmware.commit("Different");
        assert!(firmware.origin().ends_with("with changes in 1 file."));
    });
}

#[test]
fn is_careful_with_what_it_cannot_know() {
    isolated(true, |folder| {
        let firmware = Firmware::new(folder);
        let recorder = Recorder::start(&firmware.0);
        std::thread::sleep(std::time::Duration::from_millis(500));
        firmware.write("main.c", "saved while the compiler runs\n");
        firmware.compile(10);
        recorder.finish(&firmware.0.join("build/a.elf")).unwrap();
        firmware.commit("Same text");
        assert!(firmware.origin().ends_with("with changes in 1 file."));
        // A commit that is gone after an amend.
        firmware.build(12);
        firmware.git(&["commit", "-q", "--amend", "-m", "New name"]);
        firmware.git(&["reflog", "expire", "--expire=now", "--all"]);
        firmware.git(&["gc", "-q", "--prune=now"]);
        assert!(
            firmware
                .origin()
                .contains("not in this repository any more")
        );
        assert_eq!(firmware.cost(), None);
        // A damaged journal counts as empty.
        let journals = folder.join("config/builds");
        for file in fs::read_dir(journals).unwrap() {
            fs::write(file.unwrap().path(), "{").unwrap();
        }
        assert!(Journal::load(&firmware.0).builds.is_empty());
        firmware.build(12);
        assert_eq!(Journal::load(&firmware.0).builds.len(), 1);
    });
}

#[test]
fn nothing_is_remembered_without_a_repository() {
    isolated(true, |folder| {
        let firmware = Firmware(folder.join("project"));
        firmware.build(10);
        assert!(!folder.join("config").exists());
    });
}

#[test]
fn starts_a_repository_for_a_new_project() {
    isolated(true, |folder| {
        assert!(versions::can_start(folder));
        fs::write(folder.join("project/.gitignore"), "/build/\n*.log").unwrap();
        let firmware = Firmware::new(folder);
        assert!(!versions::can_start(&firmware.0.join("build")));
        let ignored = fs::read_to_string(firmware.0.join(".gitignore")).unwrap();
        assert_eq!(
            ignored,
            "/build/\n*.log\nbuild-*/\n.cache/\ncompile_commands.json\n.DS_Store\n"
        );
        firmware.build(10);
        assert_eq!(firmware.git(&["status", "--porcelain"]), "");
        assert_eq!(
            firmware.git(&["ls-files"]),
            ".gitattributes\n.gitignore\nblinkwright.toml\nmain.c"
        );
    });
}

#[test]
fn needs_a_name_and_an_approval_for_the_first_commit() {
    isolated(false, |folder| {
        let project = folder.join("project");
        fs::write(project.join("main.c"), "one\n").unwrap();
        assert_eq!(versions::start(&project, true).unwrap(), Started::NoAuthor);
        // Hooks that `git init` copies into each new repository.
        let hooks = folder.join("template/hooks");
        fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        fs::write(&hook, "#!/bin/sh\ntouch \"$HOME/started\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let settings = format!(
            "[user]\nname=Test\nemail=test@example.com\n[init]\ntemplateDir={}\n",
            folder.join("template").display()
        );
        fs::write(folder.join("settings"), settings.replace('\\', "/")).unwrap();
        fs::remove_dir_all(project.join(".git")).unwrap();
        let started = versions::start(&project, true).unwrap();
        assert_eq!(started, Started::NeedsApproval);
        assert!(!folder.join("started").exists());
    });
}

#[test]
fn lists_changes_with_lines_and_cost() {
    isolated(true, |folder| {
        let firmware = Firmware::new(folder);
        firmware.build(100);
        firmware.write("main.c", "one\ntwo\n");
        firmware.write("new.c", "new\n");
        firmware.write("secret.log", "x\n");
        fs::write(firmware.0.join(".git/info/exclude"), "*.log\n").unwrap();
        firmware.git(&["add", "new.c"]);
        firmware.build(104);
        let changes = versions::changes(&firmware.0).unwrap();
        let files: Vec<_> = changes
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.kind, f.staged, f.added, f.removed))
            .collect();
        assert_eq!(
            files,
            [
                ("main.c", "modified", "none", Some(1), Some(0)),
                ("new.c", "added", "all", Some(1), Some(0)),
            ]
        );
        assert_eq!(changes.branch.as_deref(), Some("main"));
        assert_eq!(changes.cost.unwrap().flash, 4);
        let patch = versions::patch(&firmware.0, "main.c").unwrap();
        assert!(patch.contains("+two") && !patch.contains("-one"), "{patch}");
        // Ignored files and files elsewhere stay private.
        for path in ["secret.log", "../settings", "/etc/hosts"] {
            assert!(versions::patch(&firmware.0, path).is_err(), "{path}");
        }
    });
}
