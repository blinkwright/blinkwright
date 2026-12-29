//! Whole updates of a device in memory, with everything that goes wrong.

use std::{
    collections::VecDeque,
    io::{self, Write as _},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use ciborium::Value;
use sha2::{Digest, Sha256};

use crate::{
    Client, Error, Flow, Framing, Image, Options, Protocol, RefusalKind, Step, Timing, Transport,
    Updated,
    cbor::{self, Map},
    frame::{Unwrapper, wrap},
    update,
};

/// What the bootloader does with a new image.
#[derive(Clone, Copy, PartialEq)]
enum Boot {
    Accepts,
    Refuses,
    /// The program restarts before anybody can confirm it.
    GoesBack,
    Hangs,
    Never,
}

/// What happens to a packet on its way.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    LoseRequest,
    LoseAnswer,
    AnswerTwice,
    /// The connection is lost before the packet arrives, or after it.
    CutBefore,
    CutAfter,
}

struct Device {
    framing: Framing,
    unwrapper: Unwrapper,
    /// The newest version that it knows.
    protocol: Protocol,
    /// The first one runs.
    slots: [Option<Image>; 2],
    pending: bool,
    confirmed: bool,
    slot_size: usize,
    received: Vec<u8>,
    expected: usize,
    whole: Vec<u8>,
    boot: Boot,
    hung: bool,
    /// The port is gone until it was opened this often again.
    gone: u32,
    away: bool,
    confirms: bool,
    has_images: bool,
    /// By the number of the upload, from 0.
    ways: Vec<(usize, Way)>,
    uploads: usize,
    longest: usize,
    out: VecDeque<Vec<u8>>,
}

type Entries = Vec<(&'static str, Value)>;

/// The group is there in version 2 only.
type Refused = (Option<u16>, u64);

fn image(version: u8, size: usize) -> Image {
    let mut bytes = vec![0; 32];
    bytes[..4].copy_from_slice(&0x96f3_b83d_u32.to_le_bytes());
    bytes[8] = 32;
    bytes[12..16].copy_from_slice(&(size as u32).to_le_bytes());
    bytes[20] = version;
    bytes.extend((0..size).map(|n| (n / 3) as u8 ^ version));
    let hash = Sha256::digest(&bytes);
    bytes.extend([0x07, 0x69, 40, 0, 0x10, 0, 32, 0]);
    bytes.extend(hash);
    Image::parse(bytes).unwrap()
}

impl Device {
    fn new() -> Self {
        Self {
            framing: Framing::Console,
            unwrapper: Unwrapper::new(Framing::Console),
            protocol: Protocol::V2,
            slots: [Some(image(1, 900)), None],
            pending: false,
            confirmed: true,
            slot_size: 100_000,
            received: Vec::new(),
            expected: 0,
            whole: Vec::new(),
            boot: Boot::Accepts,
            hung: false,
            gone: 0,
            away: false,
            confirms: true,
            has_images: true,
            ways: Vec::new(),
            uploads: 0,
            longest: 0,
            out: VecDeque::new(),
        }
    }

    fn client(self) -> Client<Self> {
        let mut client = Client::new(self);
        client.timing = Timing {
            answer: Duration::from_millis(15),
            erase: Duration::from_millis(30),
            attempts: 4,
        };
        client
    }

    fn print(&mut self, text: &str) {
        if self.framing == Framing::Console {
            self.out.push_back(text.into());
        }
    }

    fn handle(&mut self, packet: &[u8]) {
        self.longest = self.longest.max(packet.len());
        let version = if packet[0] >> 3 & 3 == 0 {
            Protocol::V1
        } else {
            Protocol::V2
        };
        let body = cbor::decode(&packet[8..]).unwrap();
        let upload = packet[..8][5] == 1 && packet[7] == 1;
        let way = self.ways.iter().find(|(number, _)| *number == self.uploads);
        let way = way.map(|(_, way)| *way).filter(|_| upload);
        self.uploads += usize::from(upload);
        if matches!(way, Some(Way::CutBefore | Way::CutAfter)) {
            (self.away, self.gone) = (true, 1);
        }
        if matches!(way, Some(Way::LoseRequest | Way::CutBefore)) {
            return;
        }
        let result = if version == Protocol::V2 && self.protocol == Protocol::V1 {
            Err((None, 13))
        } else {
            self.run((packet[0] & 7, packet[5], packet[7]), &body)
        };
        let answer = cbor::encode(match result {
            Ok(entries) => entries,
            Err((Some(group), code)) if version == Protocol::V2 => {
                let error = [("group", u64::from(group)), ("rc", code)];
                let error = error.map(|(key, value)| (key.into(), value.into()));
                vec![("err", Value::Map(error.to_vec()))]
            }
            Err((_, code)) => vec![("rc", code.into()), ("rsn", "because".into())],
        });
        if matches!(way, Some(Way::LoseAnswer | Way::CutAfter)) {
            return;
        }
        let mut header = packet[..8].to_vec();
        header[0] += 1;
        header[2..4].copy_from_slice(&(answer.len() as u16).to_be_bytes());
        let answer = wrap(self.framing, &[header, answer].concat());
        for _ in 0..if way == Some(Way::AnswerTwice) { 2 } else { 1 } {
            self.out.push_back(answer.clone());
        }
    }

    fn run(&mut self, command: (u8, u8, u8), body: &Map) -> Result<Entries, Refused> {
        match command {
            (2, 0, 0) => Ok(vec![("r", body.text("d").unwrap().into())]),
            (0, 0, 6) => Ok(vec![("buf_size", 384.into()), ("buf_count", 4.into())]),
            (2, 0, 5) => {
                self.restart();
                Ok(Vec::new())
            }
            _ if !self.has_images => Err((None, 8)),
            (0, 1, 0) => Ok(self.list()),
            (2, 1, 0) if body.bool("confirm") == Some(true) => {
                self.confirmed |= self.confirms;
                Ok(self.list())
            }
            (2, 1, 0) => {
                let hash = self.slots[1].as_ref().map(|image| &image.hash.0[..]);
                self.pending = hash == body.bytes("hash");
                if self.pending {
                    Ok(self.list())
                } else {
                    Err((Some(1), 8))
                }
            }
            (2, 1, 1) => self.upload(body),
            (2, 1, 5) => {
                self.slots[1] = None;
                Ok(Vec::new())
            }
            _ => Err((None, 8)),
        }
    }

    /// As `img_mgmt_upload` of Zephyr does it.
    fn upload(&mut self, body: &Map) -> Result<Entries, Refused> {
        let data = body.bytes("data").unwrap();
        let offset = body.number("off").unwrap() as usize;
        let same = body.bytes("sha") == Some(&self.whole) && !self.whole.is_empty();
        if offset == 0 && !same {
            let size = body.number("len").unwrap() as usize;
            if size > self.slot_size {
                return Err((Some(1), 30));
            }
            assert!(data.len() >= 32, "the header has to be in one piece");
            self.slots[1] = None;
            self.received.clear();
            self.expected = size;
            self.whole = body.bytes("sha").unwrap().to_vec();
        }
        if offset == self.received.len() && self.expected > 0 {
            self.received.extend(data);
        }
        let next = self.received.len();
        if next == self.expected && next > 0 {
            assert_eq!(Sha256::digest(&self.received)[..], self.whole);
            self.slots[1] = Some(Image::parse(self.received.split_off(0)).unwrap());
            self.whole.clear();
            self.expected = 0;
        }
        Ok(vec![("off", (next as u64).into())])
    }

    fn restart(&mut self) {
        self.print("*** Booting ***\n");
        self.away = self.gone > 0;
        if !self.pending {
            return;
        }
        match self.boot {
            Boot::Accepts | Boot::Hangs => {
                self.slots.swap(0, 1);
                self.confirmed = false;
                self.hung = self.boot == Boot::Hangs;
            }
            Boot::Refuses => self.slots[1] = None,
            Boot::GoesBack => {}
            Boot::Never => return,
        }
        self.pending = false;
    }

    fn list(&self) -> Entries {
        let slots = self.slots.iter().enumerate();
        let slots = slots.filter_map(|(slot, image)| {
            let image = image.as_ref()?;
            let running = slot == 0;
            let confirmed = running == self.confirmed && !(self.pending && !running);
            let entries = [
                ("slot", (slot as u64).into()),
                ("version", image.version.to_string().into()),
                ("hash", image.hash.0.clone().into()),
                ("active", running.into()),
                ("confirmed", confirmed.into()),
                ("pending", (self.pending && !running).into()),
            ];
            let entries = entries.map(|(key, value): (&str, Value)| (key.into(), value));
            Some(Value::Map(entries.to_vec()))
        });
        vec![("images", Value::Array(slots.collect()))]
    }
}

impl Transport for Device {
    fn send(&mut self, data: &[u8]) -> io::Result<()> {
        for packet in self.unwrapper.take(data).packets {
            if !self.hung {
                self.print("tick\n");
                self.handle(&packet);
            }
        }
        Ok(())
    }

    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        if self.away {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let data = self.out.pop_front();
        Ok(data.unwrap_or_else(|| {
            thread::sleep(wait);
            Vec::new()
        }))
    }

    fn framing(&self) -> Framing {
        self.framing
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.gone = self.gone.saturating_sub(1);
        self.away = self.gone > 0;
        Ok(())
    }
}

/// The new program in a file that is deleted at the end.
struct File(tempfile::TempDir);

impl File {
    fn new(image: &Image) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut file = std::fs::File::create(folder.path().join("zephyr.signed.bin")).unwrap();
        file.write_all(image.bytes()).unwrap();
        Self(folder)
    }

    fn path(&self) -> PathBuf {
        self.0.path().join("zephyr.signed.bin")
    }
}

fn options(confirm: bool) -> Options {
    Options {
        confirm,
        restart: Duration::from_millis(1500),
    }
}

fn run(client: &mut Client<Device>, confirm: bool) -> crate::Result<Updated> {
    let file = File::new(&image(2, 3000));
    update(client, &file.path(), options(confirm), &mut |_| {
        Flow::Continue(())
    })
}

#[test]
fn updates_and_confirms() {
    let mut client = Device::new().client();
    let file = File::new(&image(2, 3000));
    let mut steps = Vec::new();
    let updated = update(&mut client, &file.path(), options(true), &mut |step| {
        steps.push(step);
        Flow::Continue(())
    });
    let updated = updated.unwrap();
    assert!(updated.confirmed && !updated.same);
    assert_eq!(updated.version.to_string(), "2.0.0");
    let total = image(2, 3000).bytes().len();
    let sent = |sent| Step::Uploading { sent, total };
    assert_eq!(steps[..2], [Step::Comparing, sent(0)]);
    assert!(steps.contains(&sent(total)));
    assert_eq!(steps.last(), Some(&Step::Confirming));
    let device = client.into_transport();
    assert!(device.confirmed);
    // The length and the checksum have to fit into the buffer too.
    assert_eq!(device.longest, 380);
}

#[test]
fn leaves_the_new_program_on_trial() {
    let mut client = Device::new().client();
    let updated = run(&mut client, false).unwrap();
    assert!(!updated.confirmed && !updated.same);
    assert!(!client.transport.confirmed);
    // Another update has no slot now.
    let file = File::new(&image(3, 50));
    let again = update(&mut client, &file.path(), options(true), &mut |_| {
        Flow::Continue(())
    });
    assert!(matches!(again, Err(Error::OnTrial { version }) if version == "2.0.0"));
    // The same one can be confirmed, without sending it.
    let uploads = client.transport.uploads;
    let updated = run(&mut client, true).unwrap();
    assert!(updated.same && updated.confirmed);
    assert_eq!(client.transport.uploads, uploads);
}

#[test]
fn text_of_the_program_is_handed_out() {
    let text = Arc::new(Mutex::new(Vec::new()));
    let seen = text.clone();
    let client = Device::new().client();
    let mut client = client.on_text(move |part| seen.lock().unwrap().extend(part));
    assert_eq!(client.echo("hello").unwrap(), "hello");
    client.reset().unwrap();
    client.listen(Duration::from_millis(5)).unwrap();
    let text = String::from_utf8(text.lock().unwrap().clone()).unwrap();
    assert_eq!(text, "tick\ntick\n*** Booting ***\n");
}

#[test]
fn repeats_what_was_lost() {
    use Way::{AnswerTwice, LoseAnswer, LoseRequest};
    let last = {
        let mut client = Device::new().client();
        run(&mut client, true).unwrap();
        client.transport.uploads - 1
    };
    for ways in [
        vec![(0, LoseRequest)],
        vec![(0, LoseAnswer)],
        vec![(3, LoseRequest), (4, LoseRequest), (5, LoseRequest)],
        vec![(2, LoseAnswer), (3, LoseAnswer), (6, AnswerTwice)],
        // The device has forgotten the upload when the last piece comes again.
        vec![(last, LoseAnswer)],
    ] {
        let mut device = Device::new();
        device.ways = ways;
        let mut client = device.client();
        assert!(run(&mut client, true).unwrap().confirmed);
    }
}

#[test]
fn connects_again_and_goes_on() {
    use Way::{CutAfter, CutBefore};
    let last = {
        let mut client = Device::new().client();
        run(&mut client, true).unwrap();
        client.transport.uploads - 1
    };
    for (ways, more) in [
        (vec![(0, CutBefore)], 1),
        (vec![(3, CutBefore)], 2),
        (vec![(3, CutAfter), (6, CutBefore), (9, CutAfter)], 6),
        // All of it has arrived, and nothing is sent again.
        (vec![(last, CutAfter)], 0),
    ] {
        let mut device = Device::new();
        device.ways = ways;
        let mut client = device.client();
        assert!(run(&mut client, true).unwrap().confirmed);
        // What had arrived is not sent once more.
        assert!(client.transport.uploads <= last + 1 + more);
    }
    // A device that is really gone ends it.
    let mut device = Device::new();
    device.ways = (3..99).map(|number| (number, CutBefore)).collect();
    let error = run(&mut device.client(), true).unwrap_err();
    assert!(matches!(error, Error::Connection(_)), "{error}");
}

#[test]
fn gives_up_and_goes_on_later() {
    let mut device = Device::new();
    device.ways = (4..8).map(|number| (number, Way::LoseRequest)).collect();
    let mut client = device.client();
    let new = image(2, 3000);
    let mut nothing = |_| Flow::Continue(());
    let stopped = client.upload(&new, &mut nothing).unwrap_err();
    let Error::Stopped { sent, total } = stopped else {
        panic!("{stopped}");
    };
    assert!(sent > 900 && total == new.bytes().len());
    let mut offsets = Vec::new();
    let mut progress = |sent| {
        offsets.push(sent);
        Flow::Continue(())
    };
    client.upload(&new, &mut progress).unwrap();
    assert_eq!(offsets[..2], [0, sent]);
}

#[test]
fn can_be_cancelled_between_pieces() {
    let mut client = Device::new().client();
    let file = File::new(&image(2, 3000));
    let cancelled = update(
        &mut client,
        &file.path(),
        options(true),
        &mut |step| match step {
            Step::Uploading { sent: 500.., .. } => Flow::Break(()),
            _ => Flow::Continue(()),
        },
    );
    assert!(matches!(
        cancelled,
        Err(Error::Cancelled { restarted: false })
    ));
    assert!(client.transport.slots[1].is_none());
    assert!(!client.transport.pending);
}

#[test]
fn never_reports_a_success_that_was_none() {
    for (boot, expected) in [
        (Boot::Refuses, "did not accept it"),
        (Boot::GoesBack, "MCUboot went back"),
        (Boot::Hangs, "has not answered"),
        (Boot::Never, "did not restart"),
    ] {
        let mut device = Device::new();
        device.boot = boot;
        let error = run(&mut device.client(), true).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
    let mut device = Device::new();
    device.confirms = false;
    let error = run(&mut device.client(), true).unwrap_err();
    assert!(matches!(error, Error::NotConfirmed));
}

/// USB of the chip itself ends with the program.
#[test]
fn waits_for_a_port_that_comes_back() {
    let mut device = Device::new();
    device.gone = 2;
    let mut client = device.client();
    assert!(run(&mut client, true).unwrap().confirmed);
    assert_eq!(client.transport.gone, 0);
}

#[test]
fn goes_back_to_version_1() {
    let mut device = Device::new();
    device.protocol = Protocol::V1;
    device.slot_size = 100;
    let mut client = device.client();
    let error = run(&mut client, true).unwrap_err();
    assert_eq!(client.protocol(), Protocol::V1);
    let Error::Refused(refusal) = error else {
        panic!("{error}");
    };
    assert_eq!((refusal.group, refusal.code), (None, 30));
    assert_eq!(refusal.reason.as_deref(), Some("because"));
    client.transport.slot_size = 10_000;
    assert!(run(&mut client, true).unwrap().confirmed);
}

#[test]
fn says_why_the_device_refuses() {
    let mut device = Device::new();
    device.slot_size = 100;
    let error = run(&mut device.client(), true).unwrap_err();
    assert!(matches!(&error, Error::Refused(r) if r.kind() == RefusalKind::TooLarge));
    assert!(error.to_string().contains("larger than the slot"));

    let mut device = Device::new();
    device.has_images = false;
    let error = run(&mut device.client(), true).unwrap_err().to_string();
    assert!(error.contains("CONFIG_MCUMGR_GRP_IMG=y"), "{error}");

    let mut device = Device::new();
    device.hung = true;
    let error = run(&mut device.client(), true).unwrap_err();
    assert!(matches!(error, Error::NoAnswer { text: false }));
}

#[test]
fn works_without_the_lines_of_a_console() {
    let mut device = Device::new();
    device.framing = Framing::Raw;
    device.unwrapper = Unwrapper::new(Framing::Raw);
    assert!(run(&mut device.client(), true).unwrap().confirmed);
}
