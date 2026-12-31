//! Writes everything that is known about a halted chip to a file, and opens it
//! later as if the chip was still there.

use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read as _},
    ops::Range,
    path::Path,
};

use api::{Reason, State};
use peripherals::{Device, Register as Peripheral, read_blocks};
use probe::{
    Architecture, Halt, Probe, Register, Watchpoint, WatchpointLimits, cortex_m::has_floats,
};
use serde::{Deserialize, Serialize};
use symbols::Program;

use crate::{Error, Result, core::Core, error, session::Session, vectors};

/// Begins every file. The number changes with the format.
const MAGIC: &[u8] = b"Blinkwright saved state 1\n";
/// Read at once. A part that cannot be read is left out.
const PART: u32 = 1024;
/// More RAM is not saved as one piece, because it is not all there.
const LARGEST_RAM: u32 = 4 * 1024 * 1024;
const LARGEST_FILE: u64 = 512 * 1024 * 1024;
const VTOR: u32 = 0xE000_ED08;
/// The interrupts, the system control block without the debug registers, and
/// the floating point unit. Reading these changes nothing.
const SYSTEM: [Range<u32>; 4] = [
    0xE000_E014..0xE000_E020,
    0xE000_E100..0xE000_E500,
    0xE000_ED00..0xE000_EDA0,
    0xE000_EF30..0xE000_EF50,
];

#[derive(Serialize, Deserialize)]
struct Header {
    chip: String,
    core: String,
    device: Option<String>,
    reason: Reason,
    registers: Vec<(u16, u32)>,
    /// Address and length. The bytes follow after this header, in this order.
    parts: Vec<(u32, u32)>,
    /// Length of the compiled program, which comes last.
    program: u64,
}

/// What a file contains.
pub(crate) struct Saved {
    pub chip: String,
    pub core: String,
    pub device: Option<String>,
    pub reason: Reason,
    pub program: Program,
    /// The file of the program.
    pub image: Vec<u8>,
    pub probe: Box<dyn Probe>,
}

/// Saves the chip. `image` is the file of the program that runs on it.
pub(crate) fn save(
    session: &mut Session,
    program: &Program,
    device: Option<&Device>,
    chip: &str,
    image: &[u8],
    file: &Path,
) -> Result<()> {
    let State::Halted(stop) = &session.state else {
        return error("the program runs; halt it to save its state");
    };
    if session.looks_at_thread() {
        return error("go back to the thread that runs, then save the state");
    }
    let reason = stop.reason;
    let core = &mut session.core;
    if core.architecture != Architecture::Arm {
        return error("only the state of an Arm core can be saved so far");
    }
    let mut parts = Parts::default();
    for range in ram(program, core)? {
        parts.read(core, range);
    }
    for (address, content) in program.sections() {
        parts.read(core, *address..*address + content.len() as u32);
    }
    let vectors = core.word(VTOR).unwrap_or(0);
    parts.read(core, vectors..vectors.saturating_add(PART));
    for range in SYSTEM {
        parts.read(core, range);
    }
    for peripheral in device.iter().flat_map(|device| &device.peripherals) {
        let registers = &peripheral.registers;
        let quiet = |one: &&Peripheral| one.readable && !one.changes_when_read;
        let wanted: Vec<_> = registers.iter().filter(quiet).collect();
        for block in read_blocks(registers, &wanted) {
            parts.read(core, block.address..block.address + block.length);
        }
    }
    let floats = has_floats(core.probe.as_mut());
    let floats = (0..if floats { 32 } else { 0 }).map(Register::float);
    let all = Architecture::Arm.registers().into_iter().chain(floats);
    let registers = all.map(|register| Ok((register.0, core.read(register)?)));
    let header = Header {
        chip: chip.into(),
        core: session.connection.core.clone(),
        device: session.connection.device.clone(),
        reason,
        registers: registers.collect::<Result<_>>()?,
        parts: parts
            .0
            .iter()
            .map(|(at, d)| (*at, d.len() as u32))
            .collect(),
        program: image.len() as u64,
    };
    if is_something_else(file) {
        return Err(wrong(
            file,
            "is there already and is no saved state; choose another name",
        ));
    }
    let mut content = MAGIC.to_vec();
    content.extend(serde_json::to_vec(&header).expect("a header is valid JSON"));
    content.push(b'\n');
    content.extend(parts.0.iter().flat_map(|(_, data)| data));
    content.extend(image);
    fs::write(file, content).map_err(|error| wrong(file, &error.to_string()))
}

/// Only an older state may be replaced, never a file of the project.
fn is_something_else(file: &Path) -> bool {
    let mut start = Vec::new();
    match fs::File::open(file) {
        Ok(found) => {
            let read = found.take(MAGIC.len() as u64).read_to_end(&mut start);
            read.is_err() || start != MAGIC
        }
        Err(error) => error.kind() != ErrorKind::NotFound,
    }
}

fn wrong(file: &Path, problem: &str) -> Error {
    Error(format!("{}: {problem}", file.display()))
}

/// Where the variables and the stack are, with everything between them, such as
/// the heap and the stacks of threads.
fn ram(program: &Program, core: &mut Core) -> Result<Vec<Range<u32>>> {
    let vectors = vectors::address(program, core);
    let mut stacks = vec![core.word(vectors).unwrap_or(0)];
    for register in [Register::MSP, Register::PSP] {
        stacks.push(core.read(register)?);
    }
    let mut found: Vec<Range<u32>> = program.data_ranges().to_vec();
    let is_ram = |address: &u32| (0x1000_0000..0x4000_0000).contains(address);
    found.extend(stacks.into_iter().filter(is_ram).map(|top| top..top));
    found.sort_by_key(|range| range.start);
    let mut joined: Vec<Range<u32>> = Vec::new();
    for range in found {
        match joined.last_mut() {
            Some(last) if range.end.saturating_sub(last.start) <= LARGEST_RAM => {
                last.end = last.end.max(range.end);
            }
            _ => joined.push(range),
        }
    }
    Ok(joined)
}

/// Memory that was read, by address.
#[derive(Default)]
struct Parts(Vec<(u32, Vec<u8>)>);

impl Parts {
    fn read(&mut self, core: &mut Core, range: Range<u32>) {
        let mut address = range.start & !3;
        while address < range.end {
            // Views show whole rows, so parts end at round addresses.
            let end = (address & !(PART - 1)).saturating_add(PART);
            let end = end.min(range.end.next_multiple_of(4));
            let mut data = vec![0; (end - address) as usize];
            if core.read_memory(address, &mut data).is_ok() {
                self.add(address, data);
            }
            address = end;
        }
    }

    fn add(&mut self, address: u32, data: Vec<u8>) {
        match self.0.last_mut() {
            Some((start, before)) if *start as usize + before.len() == address as usize => {
                before.extend(data);
            }
            _ => self.0.push((address, data)),
        }
    }
}

pub(crate) fn open(file: &Path) -> Result<Saved> {
    let damaged = || wrong(file, "this is no saved state, or it is damaged");
    let read = |error: std::io::Error| wrong(file, &error.to_string());
    if file.metadata().map_err(read)?.len() > LARGEST_FILE {
        return Err(damaged());
    }
    let content = fs::read(file).map_err(read)?;
    let rest = content.strip_prefix(MAGIC).ok_or_else(damaged)?;
    let end = rest.iter().position(|byte| *byte == b'\n');
    let (header, mut rest) = rest.split_at(end.ok_or_else(damaged)?);
    let header: Header = serde_json::from_slice(header).map_err(|_| damaged())?;
    rest = &rest[1..];
    let mut take = |length: u64| {
        let length = usize::try_from(length).ok()?;
        let (part, after) = rest.split_at_checked(length)?;
        rest = after;
        Some(part)
    };
    let mut parts = Vec::new();
    for (address, length) in header.parts {
        let data = take(length.into()).ok_or_else(damaged)?;
        parts.push((address, data.to_vec()));
    }
    let image = take(header.program).ok_or_else(damaged)?;
    let program = if image.is_empty() {
        Program::empty()
    } else {
        Program::parse(image).map_err(|error| wrong(file, &error.to_string()))?
    };
    let chip = Chip {
        registers: header.registers.into_iter().collect(),
        parts,
    };
    Ok(Saved {
        chip: header.chip,
        core: header.core,
        device: header.device,
        reason: header.reason,
        program,
        image: image.to_vec(),
        probe: Box::new(chip),
    })
}

/// A chip that is only a memory. It never runs.
struct Chip {
    registers: HashMap<u16, u32>,
    parts: Vec<(u32, Vec<u8>)>,
}

pub(crate) const NOTHING_RUNS: &str =
    "this is a saved state, in which nothing can run or change. Stop debugging to use the chip";

fn nothing_runs<T>() -> probe::Result<T> {
    Err(probe::Error::Unsupported(NOTHING_RUNS.into()))
}

impl Chip {
    fn byte(&self, address: u32) -> Option<u8> {
        self.parts.iter().find_map(|(start, data)| {
            let distance = address.checked_sub(*start)?;
            data.get(distance as usize).copied()
        })
    }
}

impl Probe for Chip {
    fn version(&self) -> String {
        String::new()
    }

    fn target_voltage_mv(&mut self) -> probe::Result<Option<u32>> {
        Ok(None)
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> probe::Result<()> {
        // Usually all of it is in one part.
        let whole = self.parts.iter().find_map(|(start, part)| {
            let from = address.checked_sub(*start)? as usize;
            part.get(from..from + data.len())
        });
        if let Some(whole) = whole {
            data.copy_from_slice(whole);
            return Ok(());
        }
        for (index, byte) in data.iter_mut().enumerate() {
            let at = address.wrapping_add(index as u32);
            *byte = self.byte(at).ok_or_else(|| {
                probe::Error::Target(format!("{at:#010x} was not saved, so it cannot be read"))
            })?;
        }
        Ok(())
    }

    fn read_register(&mut self, register: Register) -> probe::Result<u32> {
        let value = self.registers.get(&register.0).copied();
        value.ok_or_else(|| probe::Error::Target(format!("{} was not saved", register.name())))
    }

    fn halted(&mut self) -> probe::Result<Option<Halt>> {
        Ok(Some(Halt::Request))
    }

    fn halt(&mut self) -> probe::Result<()> {
        Ok(())
    }

    fn write_memory(&mut self, _: u32, _: &[u8]) -> probe::Result<()> {
        nothing_runs()
    }

    fn run(&mut self) -> probe::Result<()> {
        nothing_runs()
    }

    fn step(&mut self) -> probe::Result<()> {
        nothing_runs()
    }

    fn reset_and_halt(&mut self) -> probe::Result<()> {
        nothing_runs()
    }

    fn write_register(&mut self, _: Register, _: u32) -> probe::Result<()> {
        nothing_runs()
    }

    fn breakpoint_limit(&mut self) -> probe::Result<usize> {
        Ok(0)
    }

    fn set_breakpoint(&mut self, _: u32) -> probe::Result<()> {
        nothing_runs()
    }

    fn clear_breakpoint(&mut self, _: u32) -> probe::Result<()> {
        Ok(())
    }

    fn watchpoint_limits(&mut self) -> probe::Result<WatchpointLimits> {
        Ok(WatchpointLimits { count: 0, size: 4 })
    }

    fn set_watchpoint(&mut self, _: &Watchpoint) -> probe::Result<()> {
        nothing_runs()
    }

    fn clear_watchpoint(&mut self, _: &Watchpoint) -> probe::Result<()> {
        Ok(())
    }

    fn watchpoint_hit(&mut self) -> probe::Result<Option<u32>> {
        Ok(None)
    }

    fn program(&mut self, _: &Path) -> probe::Result<()> {
        nothing_runs()
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, path::PathBuf};

    use api::BreakpointState;

    use super::*;
    use crate::{
        breakpoints::Plan,
        rules::{Key, Mark},
    };

    #[test]
    fn reads_across_parts_but_not_beyond_them() {
        let mut chip = Chip {
            registers: HashMap::from([(15, 0x0800_0100)]),
            parts: vec![(0x1000, vec![1, 2, 3, 4]), (0x1004, vec![5, 6])],
        };
        let mut data = [0; 4];
        chip.read_memory(0x1002, &mut data).unwrap();
        assert_eq!(data, [3, 4, 5, 6]);
        let error = chip.read_memory(0x1003, &mut data).unwrap_err();
        assert!(error.to_string().contains("0x00001006"), "{error}");
        assert_eq!(chip.read_register(Register::PC).unwrap(), 0x0800_0100);
        assert!(chip.read_register(Register::SP).is_err());
        assert!(chip.run().is_err() && chip.write_memory(0x1000, &[0]).is_err());
    }

    #[test]
    fn a_refused_breakpoint_is_not_shown_as_ready() {
        // Nothing can be set in a saved state.
        let chip = Chip {
            registers: HashMap::new(),
            parts: Vec::new(),
        };
        let opened = crate::open::Opened {
            id: "saved:test".into(),
            name: "test".into(),
            probe: Box::new(chip),
            lease: None,
            saved: Some(("Cortex-M4".into(), None)),
            note: None,
        };
        let project = "[project]\nname = \"test\"\n[target]\nchip = \"STM32F405RG\"";
        let project = toml::from_str(project).unwrap();
        let mut session = Session::new(opened, &project, &Program::empty()).unwrap();
        let (file, line, address) = (PathBuf::from("main.c"), 5, 0x0800_0200);
        let mark = Mark {
            key: Key::Line(file.clone(), line),
            rule: api::Rule::default(),
        };
        let mut plan = Plan {
            breakpoints: vec![api::Breakpoint {
                file,
                line,
                rule: api::Rule::default(),
                hits: 0,
                state: BreakpointState::Ready { line },
            }],
            addresses: BTreeMap::from([(address, vec![mark])]),
        };
        session.set_breakpoints(plan.addresses.clone()).unwrap();
        plan.refuse(&session.refused);
        let state = &plan.breakpoints[0].state;
        assert!(
            matches!(state, BreakpointState::Wrong { why } if why.contains("saved state")),
            "{state:?}"
        );
        assert!(plan.addresses.is_empty());
    }

    #[test]
    fn a_search_ends_with_the_memory_and_keeps_what_it_found() {
        let chip = Chip {
            registers: HashMap::new(),
            parts: vec![(0, vec![1; 4096])],
        };
        let mut core = Core::new(Box::new(chip), None, None);
        let mut find = |from, pattern: &[u8], first_only| {
            crate::memory::find(&mut core, from, 8192, pattern, first_only)
        };
        let first = find(0, &[1], true).unwrap();
        assert_eq!((first.found, first.end), (vec![0], None));
        for (pattern, first_only, count) in [(1, false, 1000), (2, false, 0), (2, true, 0)] {
            let all = find(0, &[pattern], first_only).unwrap();
            assert_eq!((all.found.len(), all.end), (count, Some(4096)));
        }
        // The last bytes are not lost because the block goes on behind them.
        let last = find(5, &[1; 4091], false).unwrap();
        assert_eq!((last.found, last.end), (vec![5], Some(4096)));
        assert!(find(4096, &[1], false).is_err());
    }

    #[test]
    fn interrupted_memory_exports_keep_the_previous_file() {
        let chip = Chip {
            registers: HashMap::new(),
            parts: vec![(0, vec![7; 4097])],
        };
        let mut core = Core::new(Box::new(chip), None, None);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("memory.bin");
        std::fs::write(&file, "previous").unwrap();
        assert!(crate::memory::save(&mut core, 0, 8192, &file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"previous");
        let (sender, reader) = crate::outbox::channel();
        core.read_cancelled = Some(sender.disconnected());
        drop(reader);
        assert!(
            crate::memory::save(&mut core, 0, 4097, &file)
                .unwrap_err()
                .0
                .contains("cancelled")
        );
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read(&file).unwrap(), b"previous");
        core.read_cancelled = None;
        crate::memory::save(&mut core, 0, 4097, &file).unwrap();
        assert_eq!(std::fs::read(file).unwrap(), vec![7; 4097]);
    }

    #[test]
    fn compares_across_blocks_and_skips_only_the_program_checksum() {
        let mut data = vec![0; 8200];
        data[4094] = 1;
        data[4099] = 2;
        data[8199] = 3;
        let chip = Chip {
            registers: HashMap::new(),
            parts: vec![(0, data)],
        };
        let mut core = Core::new(Box::new(chip), None, None);
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len(8200).unwrap();
        let result = crate::memory::compare_file(&mut core, 0, file.path()).unwrap();
        assert_eq!(result.compared, 8200);
        assert_eq!(result.differences.len(), 2);
        assert_eq!(result.differences[0].found, [1, 0, 0, 0, 0, 2]);
        assert_eq!(result.differences[0].wanted, [0; 6]);
        let changes = crate::memory::compare_section(&mut core, 0, &[0; 8200], Some(4090)).unwrap();
        assert_eq!(changes, result.differences[1..]);
        file.as_file().set_len(8201).unwrap();
        assert!(crate::memory::compare_file(&mut core, 0, file.path()).is_err());
        file.as_file().set_len(16 * 1024 * 1024 + 1).unwrap();
        let error = crate::memory::compare_file(&mut core, 0, file.path()).unwrap_err();
        assert!(error.0.contains("16 MiB"));
    }

    #[test]
    fn other_files_are_refused() {
        let file = std::env::temp_dir().join(format!("blinkwright-saved-{}", std::process::id()));
        for content in [
            b"\x7fELF".to_vec(),
            MAGIC.to_vec(),
            [MAGIC, b"{}\n"].concat(),
            // The header promises more than there is.
            [
                MAGIC,
                br#"{"chip":"X","core":"","device":null,"reason":"fault","registers":[],"parts":[[0,4294967295]],"program":0}"#,
                b"\n",
            ]
            .concat(),
        ] {
            fs::write(&file, content).unwrap();
            let error = open(&file).err().unwrap();
            assert!(error.0.contains("damaged"), "{error}");
        }
        fs::remove_file(&file).unwrap();
    }
}
