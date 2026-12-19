//! Says in words why the chip stopped at a fault.

use probe::Register;

use crate::{Result, core::Core};

const CFSR: u32 = 0xE000_ED28;
const HFSR: u32 = 0xE000_ED2C;
const MMFAR: u32 = 0xE000_ED34;
const BFAR: u32 = 0xE000_ED38;

/// Reads the fault registers. Empty if the core is not in a fault handler.
pub(crate) fn explain(core: &mut Core) -> Result<Vec<String>> {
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
