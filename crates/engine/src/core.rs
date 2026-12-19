//! The connected chip, as the rest of the engine sees it.

use std::collections::HashMap;

use probe::{Halt, Probe, Register};
use symbols::{Context, register};

use crate::{Result, error};

pub(crate) struct Core {
    pub probe: Box<dyn Probe>,
    /// Registers read since the core halted.
    registers: HashMap<Register, u32>,
    halted: bool,
}

impl Core {
    pub fn new(probe: Box<dyn Probe>) -> Self {
        Self {
            probe,
            registers: HashMap::new(),
            halted: false,
        }
    }

    /// Asks the chip whether it runs.
    pub fn poll(&mut self) -> Result<Option<Halt>> {
        let halt = self.probe.halted()?;
        if halt.is_some() != self.halted {
            self.registers.clear();
            self.halted = halt.is_some();
        }
        Ok(halt)
    }

    pub fn halt(&mut self) -> Result<()> {
        self.probe.halt()?;
        self.moved(true);
        Ok(())
    }

    pub fn run(&mut self) -> Result<()> {
        self.moved(false);
        Ok(self.probe.run()?)
    }

    pub fn step(&mut self) -> Result<()> {
        self.moved(true);
        Ok(self.probe.step()?)
    }

    /// The registers are not the same any more.
    pub fn moved(&mut self, halted: bool) {
        self.registers.clear();
        self.halted = halted;
    }

    pub fn read(&mut self, register: Register) -> Result<u32> {
        if !self.halted {
            return error("the program runs; halt it to see the registers");
        }
        if let Some(value) = self.registers.get(&register) {
            return Ok(*value);
        }
        let value = self.probe.read_register(register)?;
        self.registers.insert(register, value);
        Ok(value)
    }

    pub fn write(&mut self, register: Register, value: u32) -> Result<()> {
        if !self.halted {
            return error("the program runs; halt it to change registers");
        }
        // Other registers can change with it, such as `sp` with `msp`.
        self.registers.clear();
        Ok(self.probe.write_register(register, value)?)
    }

    pub fn pc(&mut self) -> Result<u32> {
        Ok(self.read(Register::PC)? & !1)
    }

    pub fn sp(&mut self) -> Result<u32> {
        self.read(Register::SP)
    }

    pub fn word(&mut self, address: u32) -> Result<u32> {
        Ok(self.probe.read_u32(address)?)
    }
}

/// The register of the probe for a number that DWARF uses.
pub(crate) fn from_dwarf(number: u16) -> Option<Register> {
    Some(match number {
        0..=15 => Register(number as u8),
        register::MSP => Register::MSP,
        register::PSP => Register::PSP,
        register::S0..96 => Register::float((number - register::S0) as u8),
        _ => return None,
    })
}

impl Context for Core {
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        self.probe.read_memory(address, data).is_ok()
    }

    fn register(&mut self, number: u16) -> Option<u32> {
        if !self.halted {
            return None;
        }
        self.read(from_dwarf(number)?).ok()
    }
}
