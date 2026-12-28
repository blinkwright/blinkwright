//! Registers of peripherals, with the names that the manufacturer gave them.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use api::{
    FieldChoice, PeripheralEntry, PeripheralField, PeripheralRegister, PeripheralValue,
    RegisterEntry, RegisterMeaning,
};
use peripherals::{Device, Peripheral, Register, best_file, parse_value, read_blocks};
use probe::Probe;
use project::Project;

use crate::{Error, Result, error};

impl From<peripherals::Error> for Error {
    fn from(error: peripherals::Error) -> Self {
        Self(error.to_string())
    }
}

/// The description of the chip, read when somebody asks for it.
#[derive(Default)]
pub(crate) struct Peripherals {
    loaded: Option<(PathBuf, Device)>,
    /// The chip for which `loaded` was found.
    chosen: (String, String),
    /// Without the internet, every attempt to download takes long.
    failed: Option<(Instant, Error)>,
}

/// More would not help to find one.
const MOST_FOUND: usize = 100;
const NEXT_ATTEMPT: Duration = Duration::from_secs(60);

impl Peripherals {
    /// Never downloads, for questions that come while the user reads code.
    pub fn local(&mut self, folder: &Path, project: &Project) -> Option<&Device> {
        let target = &project.target;
        let known =
            self.loaded.is_some() && self.chosen == (target.chip.clone(), target.registers.clone());
        let here = known
            || !target.registers.is_empty()
            || best_file(&target.chip, &tools::register_files()).is_some()
            || tools::downloaded_registers(&target.chip).is_some();
        if !here {
            return None;
        }
        self.device(folder, project).ok()
    }

    pub fn device(&mut self, folder: &Path, project: &Project) -> Result<&Device> {
        let target = &project.target;
        let chosen = (target.chip.clone(), target.registers.clone());
        if self.chosen != chosen {
            *self = Self {
                chosen,
                ..Self::default()
            };
        }
        if self.loaded.is_none() {
            if let Some((when, error)) = &self.failed
                && when.elapsed() < NEXT_ATTEMPT
            {
                return Err(error.clone());
            }
            let loaded = file(folder, project).and_then(|path| {
                let device = Device::load(&path)?;
                Ok((path, device))
            });
            match loaded {
                Ok(loaded) => self.loaded = Some(loaded),
                Err(error) => {
                    self.failed = Some((Instant::now(), error.clone()));
                    return Err(error);
                }
            }
        }
        Ok(&self.loaded.as_ref().expect("just loaded").1)
    }
}

fn file(folder: &Path, project: &Project) -> Result<PathBuf> {
    let target = &project.target;
    if !target.registers.is_empty() {
        return Ok(folder.join(&target.registers));
    }
    if target.chip.is_empty() {
        return error("choose the chip in the project settings first");
    }
    if let Some(file) = best_file(&target.chip, &tools::register_files()) {
        return Ok(file);
    }
    match tools::download_registers(&target.chip) {
        Some(Ok(file)) => Ok(file),
        Some(Err(failure)) => error(format!(
            "the description of the registers of {} cannot be downloaded: {failure}",
            target.chip
        )),
        None => error(format!(
            "there is no description of the registers of {}. For an STM32, it comes with \
             STM32CubeProgrammer and with STM32CubeIDE. For others, name an SVD file in the project settings",
            target.chip
        )),
    }
}

pub(crate) fn list(device: &Device) -> Vec<PeripheralEntry> {
    let entry = |peripheral: &Peripheral| PeripheralEntry {
        name: peripheral.name.clone(),
        description: peripheral.description.clone(),
        address: peripheral.address,
    };
    device.peripherals.iter().map(entry).collect()
}

/// The registers that change when they are read.
pub(crate) fn effects(device: &Device) -> Vec<Range<u32>> {
    let registers = device.peripherals.iter().flat_map(|p| &p.registers);
    let changing = registers.filter(|register| register.changes_when_read);
    changing
        .map(|register| register.address..register.address + register.size.div_ceil(8))
        .collect()
}

pub(crate) fn describe(device: &Device, name: &str) -> Result<Vec<PeripheralRegister>> {
    let peripheral = device.peripheral(name)?;
    Ok(peripheral.registers.iter().map(register).collect())
}

pub(crate) fn find(device: &Device, text: &str) -> Vec<RegisterEntry> {
    let found = device.find(text).into_iter().take(MOST_FOUND);
    let entry = |(peripheral, register): (&Peripheral, &Register)| RegisterEntry {
        path: format!("{}.{}", peripheral.name, register.name),
        description: register.description.clone(),
        address: register.address,
    };
    found.map(entry).collect()
}

pub(crate) fn explain(device: &Device, code: &str) -> Option<RegisterMeaning> {
    let meaning = device.explain(code)?;
    Some(RegisterMeaning {
        peripheral: meaning.peripheral.name.clone(),
        exact: meaning.exact,
        register: register(meaning.register),
        field: meaning.field.map(field),
    })
}

fn register(register: &Register) -> PeripheralRegister {
    PeripheralRegister {
        name: register.name.clone(),
        description: register.description.clone(),
        address: register.address,
        size: register.size,
        readable: register.readable,
        writable: register.writable,
        changes_when_read: register.changes_when_read,
        fields: register.fields.iter().map(field).collect(),
    }
}

fn field(field: &peripherals::Field) -> PeripheralField {
    let choices = field.choices.iter().map(|choice| FieldChoice {
        value: choice.value,
        name: choice.name.clone(),
        description: choice.description.clone(),
    });
    PeripheralField {
        name: field.name.clone(),
        description: field.description.clone(),
        offset: field.offset,
        width: field.width,
        writable: field.writable,
        choices: choices.collect(),
    }
}

pub(crate) fn read(
    device: &Device,
    probe: &mut dyn Probe,
    path: &str,
) -> Result<Vec<PeripheralValue>> {
    let (name, rest) = path.split_once('.').unwrap_or((path, ""));
    let peripheral = device.peripheral(name)?;
    let all = &peripheral.registers;
    let wanted = match rest {
        "" => all.iter().collect(),
        name => vec![peripheral.register(name)?],
    };
    let mut words = Vec::new();
    let mut failure = None;
    for block in read_blocks(all, &wanted) {
        let mut data = vec![0; block.length as usize];
        // One part can be missing in this chip, or have no clock.
        if let Err(error) = probe.read_memory(block.address, &mut data) {
            failure = Some(error);
            continue;
        }
        let addresses = (block.address..).step_by(4);
        let (data, _) = data.as_chunks();
        words.extend(addresses.zip(data.iter().map(|word| u32::from_le_bytes(*word))));
    }
    if let (Some(error), true) = (failure, words.is_empty()) {
        return Err(error.into());
    }
    let value = |register: &Register| {
        let word = register.address & !3;
        let found = words.iter().find(|(address, _)| *address == word)?;
        Some((found.1 >> shift(register)) & register.mask())
    };
    let values = wanted.iter().map(|register| PeripheralValue {
        name: register.name.clone(),
        value: value(register).filter(|_| register.readable),
    });
    Ok(values.collect())
}

/// Where a short register begins in its word.
fn shift(register: &Register) -> u32 {
    (register.address & 3) * 8
}

pub(crate) fn write(device: &Device, probe: &mut dyn Probe, path: &str, value: &str) -> Result<()> {
    let mut parts = path.split('.');
    let (Some(peripheral), Some(register), field, None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return error(format!("`{path}` does not name a register"));
    };
    let peripheral = device.peripheral(peripheral)?;
    let register = peripheral.register(register)?;
    let field = field.map(|name| register.field(name)).transpose()?;
    if !field.map_or(register.writable, |field| field.writable) {
        return error(format!("{path} can only be read"));
    }
    let value = parse_value(value, field)?;
    let largest = match field {
        Some(field) => field.mask() >> field.offset,
        None => register.mask(),
    };
    if value > largest {
        return error(format!("the largest value of {path} is {largest:#x}"));
    }
    let (value, mask) = match field {
        Some(field) => (value << field.offset, field.mask()),
        None => (value, register.mask()),
    };
    let (value, mask) = (value << shift(register), mask << shift(register));

    let address = register.address & !3;
    let mut word = value;
    // Bits that are not part of the change must keep their value.
    let neighbours = peripheral
        .registers
        .iter()
        .filter(|other| other.address & !3 == address)
        .filter(|other| other.readable)
        .filter(|other| !other.writes_ones_to_clear(peripheral))
        .filter(|other| other.name != register.name || field.is_some());
    let neighbours: Vec<_> = neighbours.collect();
    if neighbours.iter().any(|other| other.changes_when_read) {
        return error(format!(
            "{path} cannot be changed alone, because reading the rest of the register would \
             disturb the program"
        ));
    }
    if !neighbours.is_empty() {
        word |= probe.read_u32(address)? & !mask;
    }
    Ok(probe.write_memory(address, &word.to_le_bytes())?)
}
