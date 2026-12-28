//! The registers of a chip's peripherals, as its manufacturer describes them
//! in an SVD file.

mod chip;
mod effects;
mod options;
mod search;
mod svd;
mod values;

use std::{fmt, path::Path};

pub use chip::best_file;
pub use options::{OptionByte, Options, read_options};
pub use search::Meaning;
pub use values::{ReadBlock, parse_value, read_blocks};

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub name: String,
    /// Sorted by name.
    pub peripherals: Vec<Peripheral>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peripheral {
    pub name: String,
    pub description: String,
    pub address: u32,
    /// Sorted by address.
    pub registers: Vec<Register>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Register {
    pub name: String,
    pub description: String,
    pub address: u32,
    /// Number of bits.
    pub size: u32,
    pub readable: bool,
    pub writable: bool,
    /// Reading it takes data away or clears a flag, which disturbs the program.
    pub changes_when_read: bool,
    /// Highest bits first.
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    pub description: String,
    /// The lowest bit.
    pub offset: u32,
    pub width: u32,
    pub writable: bool,
    /// Names of some values.
    pub choices: Vec<Choice>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub value: u32,
    pub name: String,
    pub description: String,
}

impl Device {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| Error(format!("{}: {error}", path.display())))?;
        Self::parse(&text).map_err(|error| Error(format!("{}: {error}", path.display())))
    }

    pub fn parse(text: &str) -> Result<Self> {
        svd::parse(text)
    }

    pub fn peripheral(&self, name: &str) -> Result<&Peripheral> {
        self.peripherals
            .iter()
            .find(|peripheral| peripheral.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error(format!("this chip has no peripheral `{name}`")))
    }
}

impl Peripheral {
    /// Also `CR1` for TIM_CR1 of TIM2.
    pub fn register(&self, name: &str) -> Result<&Register> {
        let named = |register: &&Register| register.name.eq_ignore_ascii_case(name);
        let in_code = |register: &&Register| self.name_in_code(register).eq_ignore_ascii_case(name);
        let mut all = self.registers.iter();
        all.clone()
            .find(named)
            .or_else(|| all.find(in_code))
            .ok_or_else(|| Error(format!("{} has no register `{name}`", self.name)))
    }

    /// ST calls a register of the STM32C5 TIM_CR1 in its description, and CR1 in
    /// its headers.
    pub fn name_in_code<'a>(&self, register: &'a Register) -> &'a str {
        let parts = register.name.split_once('_');
        let short = parts.filter(|(kind, rest)| self.name.starts_with(kind) && !rest.is_empty());
        short.map_or(&register.name, |(_, rest)| rest)
    }
}

impl Register {
    pub fn field(&self, name: &str) -> Result<&Field> {
        self.fields
            .iter()
            .find(|field| field.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error(format!("{} has no field `{name}`", self.name)))
    }

    /// Whether writing back what was read would clear flags.
    pub fn writes_ones_to_clear(&self, peripheral: &Peripheral) -> bool {
        effects::writes_ones_to_clear(&peripheral.name, &self.name)
    }

    /// The largest value.
    pub fn mask(&self) -> u32 {
        ones(self.size)
    }
}

impl Field {
    /// The bits of the field, at their place in the register.
    pub fn mask(&self) -> u32 {
        ones(self.width) << self.offset
    }

    pub fn value(&self, register: u32) -> u32 {
        (register & self.mask()) >> self.offset
    }
}

fn ones(count: u32) -> u32 {
    if count >= 32 {
        u32::MAX
    } else {
        (1 << count) - 1
    }
}
