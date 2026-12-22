//! Writes a program into an emulated ESP32-C3 through its serial port, with
//! the tools of ESP-IDF. The chip waits for it, as a real one with its button
//! BOOT held. The first run builds the program, which takes half a minute.
//!
//! `cargo test -p engine --test esp -- --ignored`

use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use api::{RunBuild, Shutdown, WriteProgram};
use client::Client;

const FLASH: usize = 4 << 20;
const PROGRAM: usize = 0x10000;

struct Emulator(Child);

impl Drop for Emulator {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn wait<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let begin = Instant::now();
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(begin.elapsed() < Duration::from_secs(10), "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn start(program: &Path, flash: &Path) -> (Emulator, u16) {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let child = Command::new(program)
        .args(["-display", "none", "-monitor", "none", "-M", "esp32c3"])
        .args([
            "-global",
            "driver=esp32c3.gpio,property=strap_mode,value=0x02",
        ])
        .arg("-drive")
        .arg(format!("file={},if=mtd,format=raw", flash.display()))
        .arg("-serial")
        .arg(format!("tcp:127.0.0.1:{port},server,nowait"))
        .spawn()
        .unwrap();
    let emulator = Emulator(child);
    wait("QEMU does not start", || {
        TcpStream::connect(("127.0.0.1", port)).ok()
    });
    (emulator, port)
}

/// Keeps its build for the next run.
fn project(port: u16) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/esp-idf");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("esp-flash");
    fs::create_dir_all(folder.join("main")).unwrap();
    let sources = fs::read_dir(from.join("main")).unwrap().flatten();
    let sources = sources.map(|file| Path::new("main").join(file.file_name()));
    for file in sources.chain(["CMakeLists.txt".into()]) {
        let text = fs::read(from.join(&file)).unwrap();
        if fs::read(folder.join(&file)).ok().as_ref() != Some(&text) {
            fs::write(folder.join(&file), text).unwrap();
        }
    }
    let mut project = project::Project::default();
    project.target.chip = "ESP32-C3".into();
    project.debug.port = format!("socket://127.0.0.1:{port}");
    project.save(&folder).unwrap();
    dunce::canonicalize(folder).unwrap()
}

#[test]
#[ignore = "needs ESP-IDF, its QEMU, and time for the first build"]
fn writes_an_esp32_through_its_serial_port() {
    let idf = tools::esp_idf().expect("ESP-IDF");
    let qemu = idf.program("qemu-system-riscv32").expect("QEMU of ESP-IDF");
    let flash = Path::new(env!("CARGO_TARGET_TMPDIR")).join("esp-flash.bin");
    fs::write(&flash, vec![0xFF; FLASH]).unwrap();
    let (_emulator, port) = start(&qemu, &flash);
    let folder = project(port);
    let served = folder.clone();
    thread::spawn(move || engine::serve(&served).unwrap());
    let client = wait("the engine does not start", || {
        Client::connect_existing(&folder, |_| {}).ok()
    });
    client.call(&RunBuild {}).unwrap();
    client.call(&WriteProgram {}).unwrap();
    client.call(&Shutdown {}).ok();

    let program = fs::read(folder.join("build/esp-tasks.bin")).unwrap();
    let written = fs::read(&flash).unwrap();
    assert!(written[PROGRAM..].starts_with(&program));
}
