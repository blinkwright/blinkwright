//! Real MCUboot and a real Zephyr program in QEMU, whose flash is a file here.
//! Skipped if `firmware/zephyr-update` is not built, see `firmware/README.md`.

// QEMU for Windows has no memory that is a file.
#![cfg(unix)]

use std::{
    fs::{self, File, OpenOptions},
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use mcumgr::{
    Client, Error, Flow, Image, Line, Options, Protocol, RefusalKind, Slot, Step, update,
};
use sha2::{Digest, Sha256};

/// As `slots.dtsi` of the program says.
const MEMORY: u64 = 16 << 20;
const SLOT: [u64; 2] = [0x10000, 0x40000];
const SLOT_SIZE: usize = 0x31000;
/// MCUboot swaps with a free sector at the start of the second slot.
const SECTOR: usize = 0x1000;

struct Board {
    qemu: Child,
    folder: tempfile::TempDir,
    client: Client<Line>,
    text: Arc<Mutex<Vec<u8>>>,
    first: Vec<u8>,
}

impl Drop for Board {
    fn drop(&mut self) {
        self.qemu.kill().ok();
        self.qemu.wait().ok();
    }
}

impl Board {
    /// With version 1.0.0 in the first slot.
    fn start() -> Option<Self> {
        let build =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr-update/build");
        let bootloader = fs::read(build.join("mcuboot/zephyr/zephyr.bin"));
        let first = fs::read(build.join("zephyr-update/zephyr/zephyr.signed.bin"));
        let (Ok(bootloader), Ok(first)) = (bootloader, first) else {
            eprintln!("skipped: firmware/zephyr-update is not built");
            return None;
        };
        let folder = tempfile::tempdir().unwrap();
        let flash = folder.path().join("flash.bin");
        let mut content = vec![0xff; 0x80000];
        content[..bootloader.len()].copy_from_slice(&bootloader);
        let slot = SLOT[0] as usize;
        content[slot..slot + first.len()].copy_from_slice(&first);
        fs::write(&flash, content).unwrap();
        let file = OpenOptions::new().write(true).open(&flash).unwrap();
        file.set_len(MEMORY).unwrap();
        // The core takes its first stack and address from 0.
        let vectors = folder.path().join("vectors.bin");
        fs::write(&vectors, &bootloader[..8]).unwrap();

        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = free.local_addr().unwrap();
        drop(free);
        let qemu = Command::new("qemu-system-arm")
            .args(["-M", "mps2-an385,memory-backend=slots", "-object"])
            .arg(format!(
                "memory-backend-file,id=slots,size={MEMORY},share=on,mem-path={}",
                flash.display()
            ))
            .arg("-device")
            .arg(format!(
                "loader,file={},addr=0,force-raw=on",
                vectors.display()
            ))
            .args(["-display", "none", "-monitor", "none", "-serial"])
            .arg(format!("tcp:{address},server=on,wait=on"))
            .spawn();
        let Ok(qemu) = qemu else {
            eprintln!("skipped: qemu-system-arm is not installed");
            return None;
        };
        let text = Arc::new(Mutex::new(Vec::new()));
        let seen = text.clone();
        let line = open(&format!("socket://{address}"));
        let client = Client::new(line).on_text(move |part| seen.lock().unwrap().extend(part));
        let mut board = Self {
            qemu,
            folder,
            client,
            text,
            first,
        };
        board.wait_for("running for 0 s");
        Some(board)
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.text.lock().unwrap()).into_owned()
    }

    fn wait_for(&mut self, expected: &str) {
        let until = Instant::now() + Duration::from_secs(60);
        while !self.text().contains(expected) {
            assert!(Instant::now() < until, "{}", self.text());
            self.client.listen(Duration::from_millis(50)).unwrap();
        }
    }

    fn restart(&mut self) {
        println!("{}", self.text());
        self.text.lock().unwrap().clear();
        self.client.reset().unwrap();
        self.wait_for("running for 0 s");
    }

    fn flash(&self) -> File {
        let path = self.folder.path().join("flash.bin");
        let mut options = OpenOptions::new();
        options.read(true).write(true).open(path).unwrap()
    }

    fn slot(&self, slot: usize, size: usize) -> Vec<u8> {
        let mut flash = self.flash();
        flash.seek(SeekFrom::Start(SLOT[slot])).unwrap();
        let mut bytes = vec![0; size];
        flash.read_exact(&mut bytes).unwrap();
        bytes
    }

    fn file(&self, bytes: &[u8]) -> PathBuf {
        let path = self.folder.path().join("zephyr.signed.bin");
        fs::write(&path, bytes).unwrap();
        path
    }

    fn update(&mut self, bytes: &[u8], confirm: bool) -> mcumgr::Result<mcumgr::Updated> {
        let file = self.file(bytes);
        let options = Options {
            confirm,
            ..Options::default()
        };
        update(
            &mut self.client,
            &file,
            options,
            &mut |_| Flow::Continue(()),
        )
    }

    fn active(&mut self) -> Slot {
        let slots = self.client.images().unwrap();
        slots.into_iter().find(|slot| slot.active).unwrap()
    }
}

/// QEMU needs a moment before it listens.
fn open(id: &str) -> Line {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        match Line::open(id, 115_200) {
            Ok(line) => return line,
            Err(error) => assert!(Instant::now() < until, "{error}"),
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// The same program with another version and size. Its hash is made again.
fn changed(image: &[u8], version: u8, more: usize) -> Vec<u8> {
    let number = |at: usize| u32::from_le_bytes(image[at..at + 4].try_into().unwrap()) as usize;
    let size = number(12);
    let mut bytes = image[..number(8) + size].to_vec();
    bytes.resize(bytes.len() + more, 0x5a);
    bytes[12..16].copy_from_slice(&((size + more) as u32).to_le_bytes());
    bytes[20] = version;
    let hash = Sha256::digest(&bytes);
    bytes.extend([0x07, 0x69, 40, 0, 0x10, 0, 32, 0]);
    bytes.extend(hash);
    bytes
}

#[test]
fn answers_and_stores_what_was_sent() {
    let Some(mut board) = Board::start() else {
        return;
    };
    assert_eq!(board.client.echo("hello").unwrap(), "hello");
    let parameters = board.client.parameters().unwrap().unwrap();
    assert_eq!((parameters.buffer_size, parameters.buffer_count), (384, 4));
    let slots = board.client.images().unwrap();
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].version, "1.0.0");
    assert!(slots[0].active && slots[0].confirmed && slots[0].bootable);
    let first = Image::parse(board.first.clone()).unwrap();
    assert_eq!(slots[0].hash, Some(first.hash));

    let second = Image::parse(changed(&board.first, 2, 0)).unwrap();
    for (protocol, group) in [(Protocol::V1, None), (Protocol::V2, Some(1))] {
        board.client.set_protocol(protocol);
        let unknown = board.client.test(&second.hash).unwrap_err();
        assert!(matches!(unknown, Error::Refused(refusal) if refusal.group == group));
    }
    let mut last = 0;
    let started = Instant::now();
    let mut progress = |sent| {
        last = sent;
        Flow::Continue(())
    };
    board.client.upload(&second, &mut progress).unwrap();
    println!("{last} bytes in {:?}", started.elapsed());
    assert_eq!(last, second.bytes().len());
    assert!(board.slot(1, SECTOR + last)[SECTOR..] == *second.bytes());
    let slots = board.client.images().unwrap();
    assert_eq!(slots[1].hash, Some(second.hash.clone()));
    assert!(!slots[1].pending && !slots[1].active);

    board.client.erase().unwrap();
    assert!(board.slot(1, SLOT_SIZE).iter().all(|byte| *byte == 0xff));
    assert_eq!(board.client.images().unwrap().len(), 1);
    println!("{}", board.text());
}

#[test]
fn goes_back_without_a_confirmation_and_stays_with_one() {
    let Some(mut board) = Board::start() else {
        return;
    };
    let second = changed(&board.first, 2, 0);
    let updated = board.update(&second, false).unwrap();
    assert!(!updated.confirmed && !updated.same);
    assert!(board.slot(0, second.len()) == second);
    board.wait_for("version 2.0.0");
    let third = changed(&board.first, 3, 0);
    let error = board.update(&third, true).unwrap_err();
    assert!(matches!(error, Error::OnTrial { version } if version == "2.0.0"));

    board.restart();
    board.wait_for("version 1.0.0");
    let slots = board.client.images().unwrap();
    assert!(slots[0].version == "1.0.0" && slots[0].active && slots[0].confirmed);
    // It is still there, and only has to be marked again.
    assert!(slots[1].version == "2.0.0" && !slots[1].pending);

    let updated = board.update(&second, true).unwrap();
    assert!(updated.confirmed && !updated.same);
    board.restart();
    board.wait_for("version 2.0.0");
    let active = board.active();
    assert!(active.version == "2.0.0" && active.confirmed);
    assert!(board.update(&second, true).unwrap().same);
    println!("{}", board.text());
}

#[test]
fn tells_what_the_bootloader_refused() {
    let Some(mut board) = Board::start() else {
        return;
    };
    let large = changed(&board.first, 2, SLOT_SIZE);
    let error = board.update(&large, true).unwrap_err();
    assert!(matches!(&error, Error::Refused(r) if r.kind() == RefusalKind::TooLarge));

    let second = changed(&board.first, 2, 0);
    let file = board.file(&second);
    let mut flash = board.flash();
    let mut damage = |step| {
        if step == Step::Marking {
            flash.seek(SeekFrom::Start(SLOT[1] + 0x3000)).unwrap();
            flash.write_all(&[0; 64]).unwrap();
        }
        Flow::Continue(())
    };
    let options = Options::default();
    let error = update(&mut board.client, &file, options, &mut damage).unwrap_err();
    println!("{error}\n{}", board.text());
    assert!(matches!(error, Error::OldImage { kept: false, .. }));
    assert_eq!(board.active().version, "1.0.0");
}
