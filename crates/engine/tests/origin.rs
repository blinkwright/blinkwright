//! From which commit the program on the chip is. Runs in its own process, so
//! that the builds of the user are not touched. Skipped without QEMU or
//! without a build of the demo.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use api::*;
use client::Client;

const INSIDE: &str = "BLINKWRIGHT_ORIGIN_TEST";

fn connect(folder: &Path) -> Client {
    let begin = Instant::now();
    loop {
        match Client::connect_existing(folder, |_| {}) {
            Ok(client) => return client,
            Err(error) if begin.elapsed() > Duration::from_secs(5) => panic!("{error}"),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[test]
fn tells_from_which_commit_the_chip_was_programmed() {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/demo/build");
    let elf = demo.join("motor-control.elf");
    if tools::find(tools::Tool::Emulator, None).is_none() || !elf.is_file() {
        eprintln!("skipped: QEMU or the demo program is missing");
        return;
    }
    if let Some(folder) = std::env::var_os(INSIDE) {
        return identify(&PathBuf::from(folder).join("project"), &elf);
    }
    let folder = format!("blinkwright-origin-{}", std::process::id());
    let folder = std::env::temp_dir().join(folder);
    fs::create_dir_all(folder.join("project")).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    let settings = "[user]\nname=Test\nemail=test@example.com\n";
    fs::write(folder.join("settings"), settings).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
        .env(INSIDE, &folder)
        // The tools that Blinkwright installed are not in the empty settings.
        .env("PATH", tools::search_path_for_builds(None))
        .env("BLINKWRIGHT_CONFIG", folder.join("config"))
        .env("GIT_CONFIG_GLOBAL", folder.join("settings"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    fs::remove_dir_all(&folder).ok();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
}

/// Pretends to compile by copying a program that is ready.
fn build(client: &Client) {
    let report = client.call(&RunBuild {}).unwrap();
    assert!(report.success, "{report:?}");
}

fn identify(folder: &Path, elf: &Path) {
    let ready = folder.join("ready.bin");
    let mut bytes = fs::read(elf).unwrap();
    fs::write(&ready, &bytes).unwrap();
    let mut project = project::Project::default();
    project.target.chip = "STM32F407VG".into();
    project.debug.probe = "emulator".into();
    project.build.command = "cmake -E copy ready.bin build/a.elf".into();
    project.build.program = "build/a.elf".into();
    project.save(folder).unwrap();
    fs::create_dir(folder.join("build")).unwrap();
    versions::start(folder, true).unwrap();
    let served = folder.to_owned();
    thread::spawn(move || engine::serve(&served).unwrap());
    let client = connect(folder);
    build(&client);
    client.call(&Connect { program: true }).unwrap();
    let origin = client.call(&IdentifyProgram {}).unwrap();
    assert!(origin.known && origin.is_current && origin.certain);
    assert_eq!(origin.commit.unwrap().subject, "Start the project");

    // Another program is built, and the chip keeps the old one.
    let place = find(&bytes, b"motor control started").expect("a text in flash");
    bytes[place] = b'M';
    fs::write(&ready, &bytes).unwrap();
    build(&client);
    let origin = client.call(&IdentifyProgram {}).unwrap();
    assert!(origin.known && !origin.is_current);
    assert_eq!(origin.number_changed, 0);

    // The new program with a change that is not committed.
    client.call(&Connect { program: true }).unwrap();
    let origin = client.call(&IdentifyProgram {}).unwrap();
    assert!(origin.known && origin.is_current);
    assert_eq!(origin.changed, ["ready.bin"]);

    // Erased flash is no unknown program.
    client
        .call(&WriteMemory {
            address: "0x08000000".into(),
            data: vec![0xFF; 1024],
        })
        .unwrap();
    let origin = client.call(&IdentifyProgram {}).unwrap();
    assert!(origin.is_empty && !origin.known && !origin.is_current);
    client.call(&Shutdown {}).ok();
}

fn find(bytes: &[u8], text: &[u8]) -> Option<usize> {
    bytes.windows(text.len()).position(|part| part == text)
}
