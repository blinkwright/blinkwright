//! Reads the debug information of a compiled program: which address belongs to
//! which line, where the variables are, and how to find the calling functions.
//!
//! Nothing here talks to a target. Memory and registers come in through
//! [`Context`], so everything can be tested without hardware.

mod arch;
mod condition;
mod expression;
mod hand_written;
mod layout;
mod lines;
mod load;
mod types;
mod unwind;
mod value;

use std::{
    collections::{HashMap, HashSet},
    fmt,
    ops::Range,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub use arch::{Architecture, RISCV};
pub use expression::Place;
pub use layout::{Cell, Instance};
pub use lines::Resolved;
pub use types::{Kind, Member, Type, TypeId};
pub use unwind::Frame;
pub use value::{Child, Format, Value, Write};

pub type Result<T> = std::result::Result<T, Error>;

/// A problem, in words for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn error<T>(text: impl Into<String>) -> Result<T> {
    Err(Error(text.into()))
}

/// Numbers of registers as DWARF uses them for Arm.
pub mod register {
    pub const SP: u16 = 13;
    pub const LR: u16 = 14;
    pub const PC: u16 = 15;
    /// The stack pointers of interrupts and of threads. Our own numbers.
    pub const MSP: u16 = 1000;
    pub const PSP: u16 = 1001;
    /// For cores where DWARF does not number the program counter.
    pub const OWN_PC: u16 = 1002;
    /// All 64 registers of an Xtensa core, and which of them are in use.
    pub const WINDOWS: u16 = 1100;
    pub const WINDOW_BASE: u16 = 1170;
    pub const WINDOW_START: u16 = 1171;
    /// `s0` to `s31`.
    pub const S0: u16 = 64;
    /// `d0` to `d15`, pairs of the above.
    pub const D0: u16 = 256;
}

/// What the target has at this moment.
pub trait Context {
    /// Returns false if the memory cannot be read.
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool;

    /// `None` if the value is not known, for example while the core runs.
    fn register(&mut self, number: u16) -> Option<u32>;
}

/// A place in the source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub file: PathBuf,
    /// Counts from 1, as compilers do.
    pub line: u32,
}

/// Enough to know the program by its first instructions.
const ENTRY: usize = 16;

#[derive(Default)]
pub struct Program {
    architecture: Architecture,
    /// Where it begins.
    entry: u32,
    files: Vec<PathBuf>,
    rows: Vec<lines::Row>,
    functions: Vec<Function>,
    statics: Vec<Variable>,
    static_names: HashMap<String, usize>,
    types: types::Types,
    /// The section that describes how functions save registers.
    frames: Vec<u8>,
    symbols: HashMap<String, u32>,
    /// Symbols that are only numbers, not places in the program.
    constants: HashSet<String>,
    /// Symbols of sections without code, such as the end of a stack.
    names_no_code: HashSet<String>,
    /// Address and length of all parts in flash, with their content.
    sections: Vec<(u32, Vec<u8>)>,
    /// Where the variables are, without places kept free for stack and heap.
    data: Vec<Range<u32>>,
    /// The part of `data` that also has functions.
    functions_in_data: Vec<Range<u32>>,
}

#[derive(Debug)]
struct Function {
    name: String,
    range: Range<u32>,
    frame_base: Option<Vec<u8>>,
    variables: Vec<Local>,
    /// Functions that the compiler placed inside this one, outermost first.
    inlined: Vec<Inlined>,
}

#[derive(Debug)]
struct Inlined {
    name: String,
    ranges: Vec<Range<u32>>,
    /// Where it was called.
    call: Option<Location>,
}

#[derive(Debug)]
struct Local {
    variable: Variable,
    /// Where the variable exists. Empty means in the whole function.
    scope: Vec<Range<u32>>,
    /// Index into [`Function::inlined`].
    owner: Option<usize>,
}

#[derive(Clone, Debug)]
struct Variable {
    name: String,
    ty: TypeId,
    storage: Storage,
}

#[derive(Clone, Debug)]
enum Storage {
    /// A fixed address.
    Static(u32),
    /// A DWARF expression.
    Expression(Vec<u8>),
    /// The same, different for each part of the function.
    List(Vec<(Range<u32>, Vec<u8>)>),
    Constant(Vec<u8>),
    /// The compiler removed it.
    Missing,
}

/// A variable with a fixed address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Static {
    pub name: String,
    pub type_name: String,
    pub address: u32,
    pub size: u32,
}

impl Program {
    /// The program, and the content of its file.
    pub fn load(path: &Path) -> Result<(Self, Vec<u8>)> {
        let data = std::fs::read(path)
            .map_err(|e| Error(format!("cannot read {}: {e}", path.display())))?;
        let program = Self::parse(&data);
        let program = program.map_err(|e| Error(format!("{}: {e}", path.display())))?;
        Ok((program, data))
    }

    /// Knows nothing but the basic types. Memory can still be read with it.
    pub fn empty() -> Self {
        let mut program = Self::default();
        program.add_basic_types();
        program
    }

    pub fn architecture(&self) -> Architecture {
        self.architecture
    }

    /// Where the program begins, and its first bytes there.
    pub fn entry(&self) -> Option<(u32, Vec<u8>)> {
        let mut parts = self.sections.iter();
        parts.find_map(|(start, content)| {
            let offset = self.entry.checked_sub(*start)? as usize;
            let first = content.get(offset..)?.chunks(ENTRY).next()?;
            Some((self.entry, first.to_vec()))
        })
    }

    /// All variables with a fixed address, by name.
    pub fn statics(&self) -> Vec<Static> {
        let mut statics: Vec<_> = self
            .statics
            .iter()
            .filter_map(|variable| {
                let Storage::Static(address) = variable.storage else {
                    return None;
                };
                Some(Static {
                    name: variable.name.clone(),
                    type_name: self.types.name(variable.ty),
                    address,
                    size: self.types.size(variable.ty),
                })
            })
            .collect();
        statics.sort_by(|a, b| a.name.cmp(&b.name));
        statics
    }

    /// Address of a function or variable from the symbol table, which also
    /// lists assembly code.
    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols.get(name).copied()
    }

    /// Addresses of the variables whose names have this in them.
    pub fn symbols_with(&self, part: &str) -> Vec<u32> {
        let found = self.symbols.iter().filter(|(name, _)| name.contains(part));
        let mut found: Vec<_> = found.map(|(_, address)| *address).collect();
        found.sort_unstable();
        found
    }

    /// The function around an address and all of its code, with the constants
    /// behind it. Also for assembly, which has only a name.
    pub fn code_around(&self, address: u32) -> Option<(&str, Range<u32>)> {
        let sections = self.sections.iter();
        let section = sections
            .map(|(start, content)| *start..*start + content.len() as u32)
            .chain(self.functions_in_data.iter().cloned())
            .find(|range| range.contains(&address))?;
        let after = |start: &u32| *start > address && *start < section.end;
        let next = self.labels().map(|(_, start)| *start).filter(after).min();
        let end = next.unwrap_or(section.end);
        if let Some(function) = self.function_at(address) {
            let start = function.range.start;
            return Some((&function.name, start..end.max(function.range.end)));
        }
        let before = self.labels();
        let before = before.filter(|(_, start)| **start <= address && **start >= section.start);
        let (name, start) =
            before.max_by_key(|(name, start)| (**start, std::cmp::Reverse(*name)))?;
        Some((name, *start..end))
    }

    /// Where the variables are.
    pub fn data_ranges(&self) -> &[Range<u32>] {
        &self.data
    }

    /// Where the variables below an address end.
    pub fn data_end(&self, top: u32) -> Option<u32> {
        let ends = self.data.iter().map(|range| range.end);
        ends.filter(|end| *end <= top).max()
    }

    /// The variable or function at an address, with the distance from its start.
    pub fn symbol_at(&self, address: u32) -> Option<(&str, u32)> {
        if let Some(function) = self.function_at(address) {
            return Some((&function.name, address - function.range.start));
        }
        self.statics
            .iter()
            .filter_map(|variable| match variable.storage {
                Storage::Static(start) => Some((variable, address.checked_sub(start)?)),
                _ => None,
            })
            .filter(|(variable, distance)| *distance < self.types.size(variable.ty).max(1))
            .map(|(variable, distance)| (variable.name.as_str(), distance))
            .next()
    }

    /// Start and end of the function around an address.
    pub fn function_range(&self, address: u32) -> Option<Range<u32>> {
        self.function_at(address).map(|f| f.range.clone())
    }

    pub fn function_name(&self, address: u32) -> Option<&str> {
        self.function_at(address).map(|f| f.name.as_str())
    }

    /// The content of the program in flash.
    pub fn sections(&self) -> &[(u32, Vec<u8>)] {
        &self.sections
    }

    /// Takes over what is written to the chip in place of the content of the
    /// ELF file. A signature for a bootloader fills a part that is empty there.
    pub fn write_over(&mut self, address: u32, data: &[u8]) {
        for (start, content) in &mut self.sections {
            let offset = i64::from(address) - i64::from(*start);
            let from = usize::try_from(offset).unwrap_or(0);
            let skipped = usize::try_from(-offset).unwrap_or(0);
            let places = content.iter_mut().skip(from);
            for (place, byte) in places.zip(data.iter().skip(skipped)) {
                *place = *byte;
            }
        }
    }

    pub fn has_debug_information(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The symbols that name a place.
    fn labels(&self) -> impl Iterator<Item = (&String, &u32)> {
        let symbols = self.symbols.iter();
        symbols.filter(|(name, _)| !self.constants.contains(*name))
    }

    fn function_at(&self, address: u32) -> Option<&Function> {
        let index = self.functions.partition_point(|f| f.range.start <= address);
        let function = self.functions.get(index.checked_sub(1)?)?;
        function.range.contains(&address).then_some(function)
    }
}

#[cfg(test)]
mod tests {
    use super::Program;

    #[test]
    fn takes_over_what_a_signature_adds() {
        let mut program = Program::empty();
        program.sections = vec![
            (0x100, vec![0; 4]),
            (0x104, vec![5; 2]),
            (0x200, vec![7; 2]),
        ];
        // Begins before the first part, and ends in the second.
        program.write_over(0xFE, &[1, 2, 3, 4, 5, 6, 9]);
        program.write_over(0x201, &[8, 8]);
        let wanted = [
            (0x100, vec![3, 4, 5, 6]),
            (0x104, vec![9, 5]),
            (0x200, vec![7, 8]),
        ];
        assert_eq!(program.sections(), wanted);
    }
}
