//! Access to the memory before the library connects.
//!
//! The library tries only once to find the core. If the core sleeps and does
//! not answer, it resets the chip without asking, and the state of the program
//! that the user wants to look at is lost. So the core is woken up before.

use probe::{Error, Result, cortex_m::Words};

use crate::library::{Library, Port};

/// Registers of the debug port.
const ABORT: u8 = 0;
const CONTROL: u8 = 1;
const SELECT: u8 = 2;
/// Registers of the access port.
const MODE: u8 = 0;
const ADDRESS: u8 = 1;
const DATA: u8 = 3;

const CLEAR_ERRORS: u32 = 0x1E;
const POWER_UP: u32 = 0x5000_0000;
const POWERED: u32 = 0xA000_0000;
/// Words, always at the same address, with the rights of a debugger.
const SAME_WORD: u32 = 0x2300_0002;

pub struct Raw<'a>(&'a Library);

impl<'a> Raw<'a> {
    /// Only for SWD.
    pub fn open(library: &'a Library) -> Result<Self> {
        library.start_raw()?;
        // Reading the number of the port must come first.
        library.read_port(Port::Debug, 0)?;
        library.write_port(Port::Debug, ABORT, CLEAR_ERRORS)?;
        library.write_port(Port::Debug, SELECT, 0)?;
        library.write_port(Port::Debug, CONTROL, POWER_UP)?;
        if library.read_port(Port::Debug, CONTROL)? & POWERED != POWERED {
            return Err(Error::Target("the debug port has no power".into()));
        }
        library.write_port(Port::Access, MODE, SAME_WORD)?;
        Ok(Self(library))
    }
}

impl Words for Raw<'_> {
    fn read_word(&mut self, address: u32) -> Result<u32> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        self.0.read_port(Port::Access, DATA)
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        self.0.write_port(Port::Access, DATA, value)
    }

    fn read_again(&mut self, address: u32, count: usize) -> Result<Vec<u32>> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        (0..count)
            .map(|_| self.0.read_port(Port::Access, DATA))
            .collect()
    }

    fn write_again(&mut self, address: u32, value: u32, count: usize) -> Result<()> {
        self.0.write_port(Port::Access, ADDRESS, address)?;
        (0..count).try_for_each(|_| self.0.write_port(Port::Access, DATA, value))
    }
}
