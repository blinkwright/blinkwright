//! Updates a device over its serial port, as the window and the command line
//! do. The device is MCUboot with a program of Zephyr in QEMU. Skipped if
//! `firmware/zephyr-update` is not built, see `firmware/README.md`.

// QEMU for Windows has no memory that is a file.
#![cfg(unix)]

use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use api::*;
use client::Client;

/// As `slots.dtsi` of the program says.
const MEMORY: u64 = 16 << 20;
const SLOT: usize = 0x10000;

struct Device {
    qemu: Child,
    client: Client,
    folder: tempfile::TempDir,
    port: String,
    steps: Arc<Mutex<Vec<UpdateProgress>>>,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.client.call(&Shutdown {}).ok();
        self.qemu.kill().ok();
        self.qemu.wait().ok();
    }
}

fn build(file: &str) -> Option<Vec<u8>> {
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr-update/build");
    fs::read(build.join(file)).ok()
}

/// QEMU keeps the flash in a file, so it stays when the device restarts.
fn emulate(folder: &Path, bootloader: &[u8], program: &[u8]) -> Option<(Child, String)> {
    let mut content = vec![0xff; 0x80000];
    content[..bootloader.len()].copy_from_slice(bootloader);
    content[SLOT..SLOT + program.len()].copy_from_slice(program);
    let flash = folder.join("flash.bin");
    fs::write(&flash, content).unwrap();
    let file = fs::OpenOptions::new().write(true).open(&flash).unwrap();
    file.set_len(MEMORY).unwrap();
    // The core takes its first stack and address from 0.
    let vectors = folder.join("vectors.bin");
    fs::write(&vectors, &bootloader[..8]).unwrap();
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    let memory = format!(
        "memory-backend-file,id=slots,size={MEMORY},share=on,mem-path={}",
        flash.display()
    );
    let loader = format!("loader,file={},addr=0,force-raw=on", vectors.display());
    let serial = format!("tcp:{address},server=on,wait=off");
    let qemu = Command::new("qemu-system-arm")
        .args(["-M", "mps2-an385,memory-backend=slots", "-object", &memory])
        .args(["-device", &loader, "-display", "none", "-monitor", "none"])
        .args(["-serial", &serial])
        .spawn()
        .ok()?;
    Some((qemu, format!("socket://{address}")))
}

impl Device {
    fn start() -> Option<(Self, PathBuf)> {
        let bootloader = build("mcuboot/zephyr/zephyr.bin");
        let program = build("zephyr-update/zephyr/zephyr.signed.bin");
        let (Some(bootloader), Some(program)) = (bootloader, program) else {
            eprintln!("skipped: firmware/zephyr-update is not built");
            return None;
        };
        let folder = tempfile::tempdir().unwrap();
        let Some((qemu, port)) = emulate(folder.path(), &bootloader, &program) else {
            eprintln!("skipped: qemu-system-arm is not installed");
            return None;
        };
        fs::write(
            folder.path().join("CMakeLists.txt"),
            "find_package(Zephyr)\n",
        )
        .unwrap();
        let update = folder.path().join("second.bin");
        fs::write(&update, second_version(&program)).unwrap();
        let served = dunce::canonicalize(folder.path()).unwrap();
        let project = served.clone();
        thread::spawn(move || engine::serve(&served).unwrap());
        let steps: Arc<Mutex<Vec<UpdateProgress>>> = Arc::default();
        let begin = Instant::now();
        let client = loop {
            let seen = steps.clone();
            let receive = move |event: Event| {
                if let Event::Updating(progress) = event {
                    seen.lock().unwrap().push(progress);
                }
            };
            match Client::connect_existing(&project, receive) {
                Ok(client) => break client,
                Err(error) if begin.elapsed() > Duration::from_secs(5) => panic!("{error}"),
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        };
        let device = Self {
            qemu,
            client,
            folder,
            port,
            steps,
        };
        Some((device, update))
    }

    fn images(&self, keep: bool) -> Result<Vec<DeviceImage>, Failure> {
        self.client.call(&ListDeviceImages {
            port: self.port.clone(),
            baud: None,
            keep,
        })
    }

    fn update(&self, on_trial: bool, file: &str) -> Result<DeviceUpdate, Failure> {
        self.client.call(&UpdateDevice {
            port: self.port.clone(),
            baud: None,
            file: file.into(),
            on_trial,
        })
    }
}

/// The same program as version 2. Only a hash protects it, which is made again.
fn second_version(image: &[u8]) -> Vec<u8> {
    use sha2::{Digest as _, Sha256};
    let number = |at: usize| u32::from_le_bytes(image[at..at + 4].try_into().unwrap()) as usize;
    let mut bytes = image[..number(8) + number(12)].to_vec();
    bytes[20] = 2;
    let hash = Sha256::digest(&bytes);
    bytes.extend([0x07, 0x69, 40, 0, 0x10, 0, 32, 0]);
    bytes.extend(hash);
    bytes
}

#[test]
fn updates_a_device_and_keeps_the_new_program() {
    let Some((device, _)) = Device::start() else {
        return;
    };
    assert!(device.folder.path().join("second.bin").is_file());
    // QEMU needs a moment before it listens.
    let begin = Instant::now();
    let before = loop {
        match device.images(false) {
            Ok(images) => break images,
            Err(why) => assert!(begin.elapsed() < Duration::from_secs(20), "{why:?}"),
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(before.len(), 1);
    assert!(before[0].runs && before[0].version == "1.0.0");

    // Nothing was built here, and the message tells how to get an update.
    let missing = device.update(false, "").unwrap_err();
    assert!(missing.message.contains("images prepare"), "{missing:?}");

    let trial = device.update(true, "second.bin").unwrap();
    assert_eq!((trial.version.as_str(), trial.kept), ("2.0.0", false));
    let steps = device.steps.lock().unwrap().clone();
    assert!(steps.iter().any(|now| now.step == UpdateStep::Restarting));
    let sent = steps.iter().filter(|now| now.step == UpdateStep::Sending);
    assert_eq!(sent.map(|now| now.percent).max(), Some(100));

    let kept = device.images(true).unwrap();
    let runs = kept.iter().find(|one| one.runs).unwrap();
    assert!(runs.confirmed && runs.version == "2.0.0");
    assert!(device.update(false, "second.bin").unwrap().was_there);
}
