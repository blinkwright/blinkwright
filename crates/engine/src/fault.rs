//! Says in words why the chip stopped at a fault.

use probe::{Architecture, Register};
use symbols::{Context, register};

use crate::{Result, core::Core};

const CFSR: u32 = 0xE000_ED28;
const HFSR: u32 = 0xE000_ED2C;
const MMFAR: u32 = 0xE000_ED34;
const BFAR: u32 = 0xE000_ED38;

/// Reads the fault registers. Empty if the core is not in a fault handler.
pub(crate) fn explain(core: &mut Core, crashed: bool) -> Result<Vec<String>> {
    match core.architecture {
        Architecture::Arm => {}
        Architecture::RiscV => return riscv(core),
        Architecture::Xtensa if crashed => return xtensa(core),
        Architecture::Xtensa => return Ok(Vec::new()),
    }
    // Exceptions 3 to 6 are the faults.
    let exception = core.read(Register::XPSR)? & 0x1FF;
    if !(3..=6).contains(&exception) {
        return Ok(Vec::new());
    }
    let status = core.word(CFSR)?;
    let hard = core.word(HFSR)?;
    let memory = core.word(MMFAR)?;
    let bus = core.word(BFAR)?;
    Ok(describe(status, hard, memory, bus))
}

/// The chip as it was before the jump to the handler of a fault.
pub(crate) struct Crashed<'a> {
    core: &'a mut Core,
    /// Where an Xtensa core has saved its registers.
    saved: Option<u32>,
}

/// Places in the frame that Espressif's code makes after a fault.
const SAVED_PC: u32 = 4;
const SAVED_A0: u32 = 12;
const SAVED_CAUSE: u32 = 80;
const SAVED_ADDRESS: u32 = 84;

impl<'a> Crashed<'a> {
    /// The core stands at the first instruction of the handler.
    pub fn new(core: &'a mut Core) -> Self {
        let saved = saved_frame(core).ok().flatten();
        Self { core, saved }
    }
}

/// The argument of the handler.
fn saved_frame(core: &mut Core) -> Result<Option<u32>> {
    if core.architecture != Architecture::Xtensa {
        return Ok(None);
    }
    named(core, "a6").map(Some)
}

impl Context for Crashed<'_> {
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        self.core.memory(address, data)
    }

    fn register(&mut self, number: u16) -> Option<u32> {
        if let Some(saved) = self.saved {
            return match number {
                0..=15 => self
                    .core
                    .word(saved + SAVED_A0 + u32::from(number) * 4)
                    .ok(),
                register::OWN_PC => self.core.word(saved + SAVED_PC).ok(),
                // All others are on the stack.
                _ => None,
            };
        }
        // Here, the registers are still as they were.
        match number {
            register::OWN_PC => named(self.core, "mepc").ok(),
            number => self.core.register(number),
        }
    }
}

fn named(core: &mut Core, name: &str) -> Result<u32> {
    let register = core.architecture.register(name);
    core.read(register.expect("every core of this kind has it"))
}

fn riscv(core: &mut Core) -> Result<Vec<String>> {
    let cause = named(core, "mcause")?;
    let value = named(core, "mtval")?;
    let text = match cause {
        1 => format!("Code runs from {value:#010x}, where no code is allowed"),
        2 => "Unknown instruction: the program counter is in data, or `abort` was called".into(),
        4 | 6 => format!("Access to {value:#010x}, which is not aligned"),
        5 => format!("Reading from {value:#010x}, where nothing answers"),
        7 => format!("Writing to {value:#010x}, where nothing answers"),
        // Interrupts have the highest bit, and 0 is the value after a reset.
        _ => return Ok(Vec::new()),
    };
    Ok(vec![text])
}

fn xtensa(core: &mut Core) -> Result<Vec<String>> {
    let saved = named(core, "a6")?;
    let value = core.word(saved + SAVED_ADDRESS)?;
    let text = match core.word(saved + SAVED_CAUSE)? {
        0 => "Unknown instruction: the program counter is in data, or `abort` was called".into(),
        2 | 20 => format!("Code runs from {value:#010x}, where no code is allowed"),
        6 => "Division by zero".into(),
        9 => format!("Access to {value:#010x}, which is not aligned"),
        28 => format!("Reading from {value:#010x}, where nothing answers"),
        29 => format!("Writing to {value:#010x}, where nothing answers"),
        _ => return Ok(Vec::new()),
    };
    Ok(vec![text])
}

fn describe(status: u32, hard: u32, memory: u32, bus: u32) -> Vec<String> {
    let bit = |number: u32| status & (1 << number) != 0;
    let mut reasons = Vec::new();
    let mut add = |condition: bool, text: &str| {
        if condition {
            reasons.push(text.to_owned());
        }
    };
    add(bit(0), "Code runs from a place where code is not allowed");
    add(bit(1) && !bit(7), "Access to protected memory");
    add(
        bit(1) && bit(7),
        &format!("Access to protected memory at {memory:#010x}"),
    );
    add(
        bit(3) || bit(4) || bit(5),
        "The stack reaches protected memory",
    );
    add(
        bit(8),
        "An instruction could not be read: wrong function address",
    );
    add(
        bit(9) && bit(15),
        &format!("Access to the address {bus:#010x}, where nothing answers"),
    );
    add(
        bit(10) || (bit(9) && !bit(15)),
        "Access to an address where nothing answers, some instructions earlier",
    );
    add(
        bit(11) || bit(12) || bit(13),
        "The stack points to memory that does not exist: stack overflow?",
    );
    add(
        bit(16),
        "Unknown instruction: the program counter is in data",
    );
    add(
        bit(17),
        "Jump to an address without Thumb bit: wrong function pointer",
    );
    add(bit(18), "Wrong value at the return from an interrupt");
    add(bit(19), "Floating point is used but not switched on");
    add(bit(20), "Stack overflow");
    add(bit(24), "Access to an address that is not aligned");
    add(bit(25), "Division by zero");
    add(
        hard & (1 << 1) != 0,
        "The address of an interrupt handler could not be read",
    );
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_common_faults() {
        let of = |status| describe(status, 0x4000_0000, 0, 0x5000_0000);
        assert_eq!(
            of(1 << 9 | 1 << 15),
            ["Access to the address 0x50000000, where nothing answers"]
        );
        assert_eq!(of(1 << 25), ["Division by zero"]);
        assert!(of(0).is_empty());
    }
}
