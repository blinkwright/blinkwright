//! Says in words why the chip stopped at a fault.

use probe::{Architecture, Register};
use symbols::{Context, register};

use crate::{Result, core::Core};

const VTOR: u32 = 0xE000_ED08;
const CPUID: u32 = 0xE000_ED00;
/// Special settings of the core, different in each.
const ACTLR: u32 = 0xE000_E008;
/// `DISDEFWBUF`.
const NO_WRITE_BUFFER: u32 = 1 << 1;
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
    // Such a chip crashes at once, and the reasons of the core mislead.
    if is_empty(core)? {
        let text =
            "There is no program on the chip: its flash is empty. Start debugging to write one";
        return Ok(vec![text.into()]);
    }
    let status = core.word(CFSR)?;
    let hard = core.word(HFSR)?;
    let memory = core.word(MMFAR)?;
    let bus = core.word(BFAR)?;
    let reasons = describe(status, hard, memory, bus);
    if reasons.is_empty() {
        return Ok(small_core(core)?.into_iter().collect());
    }
    Ok(reasons)
}

/// The function that crashed, which is what the user looks for. The handler has
/// been called since then.
pub(crate) fn crashed(frames: &[symbols::Frame]) -> Option<usize> {
    let first = frames.iter().position(symbols::Frame::was_interrupted)?;
    // A jump to a wrong address leaves a place without a name.
    let is_known = |frame: &symbols::Frame| frame.location.is_some();
    Some(first + frames[first..].iter().position(is_known)?)
}

/// Whether the crash comes from an earlier write, and the core can stop at the
/// next one itself, see [`write_at_once`].
pub(crate) fn is_inexact(core: &mut Core) -> Result<bool> {
    const IMPRECISE: u32 = 1 << 10;
    if core.architecture != Architecture::Arm {
        return Ok(false);
    }
    Ok(core.word(CFSR)? & IMPRECISE != 0
        && core.word(ACTLR)? & NO_WRITE_BUFFER == 0
        && can_write_at_once(core)?)
}

/// The bit has no meaning in other cores, and the first versions of the
/// Cortex-M3 do not have it, so the core must show that it keeps it.
pub(crate) fn can_write_at_once(core: &mut Core) -> Result<bool> {
    if !is_cortex_m3_or_m4(core)? {
        return Ok(false);
    }
    let before = core.word(ACTLR)?;
    write_at_once(core, true)?;
    let is_on = core.word(ACTLR)? & NO_WRITE_BUFFER != 0;
    core.probe.write_memory(ACTLR, &before.to_le_bytes())?;
    Ok(is_on)
}

pub(crate) fn is_cortex_m3_or_m4(core: &mut Core) -> Result<bool> {
    const CORTEX_M3: u32 = 0xC23;
    const CORTEX_M4: u32 = 0xC24;
    if core.architecture != Architecture::Arm {
        return Ok(false);
    }
    let part = core.word(CPUID)? >> 4 & 0xFFF;
    Ok([CORTEX_M3, CORTEX_M4].contains(&part))
}

/// Usually a write waits in a buffer while the program goes on. If it fails, the
/// core stops some instructions later and does not know the address. Without the
/// buffer it stops at the write. A reset switches the buffer on again.
pub(crate) fn write_at_once(core: &mut Core, on: bool) -> Result<()> {
    let others = core.word(ACTLR)? & !NO_WRITE_BUFFER;
    let bit = if on { NO_WRITE_BUFFER } else { 0 };
    let value = (others | bit).to_le_bytes();
    Ok(core.probe.write_memory(ACTLR, &value)?)
}

/// Where the program was when it crashed, if its own handler has already
/// cleared the reason. That is so only with the monitor, see `radio.rs`.
pub(crate) fn place(frames: &[symbols::Frame]) -> Option<String> {
    let known = &frames[crashed(frames)?];
    let line = known.location.as_ref()?;
    let file = std::path::Path::new(&line.file);
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    Some(format!(
        "The program crashed in {}, {name}:{}. Its own handler ran before Blinkwright could read \
         the reason. Zephyr prints it in its log",
        known.function, line.line
    ))
}

/// Whether the core would start from erased flash.
pub(crate) fn is_empty(core: &mut Core) -> Result<bool> {
    if core.architecture != Architecture::Arm {
        return Ok(false);
    }
    let vectors = core.word(VTOR)?;
    Ok(core.word(vectors)? == u32::MAX && core.word(vectors + 4)? == u32::MAX)
}

/// A Cortex-M0, M0+ or M23 has no registers that tell the reason. The
/// instruction that failed and the registers that it has used still show it.
fn small_core(core: &mut Core) -> Result<Option<String>> {
    let vectors = core.word(VTOR)?;
    let handler = core.word(vectors + 3 * 4)? & !1;
    let back = core.read(Architecture::Arm.general(14))?;
    // Later in the handler, the stack and the registers are different.
    if core.pc()? != handler || back >> 8 != 0x00FF_FFFF {
        return Ok(None);
    }
    let frame = core.read(if back & 4 == 0 {
        Register::MSP
    } else {
        Register::PSP
    })?;
    let mut registers = [0; 8];
    for (number, value) in registers.iter_mut().enumerate() {
        *value = match number {
            0..=3 => core.word(frame + number as u32 * 4)?,
            _ => core.read(Architecture::Arm.general(number as u16))?,
        };
    }
    let place = core.word(frame + 24)?;
    let state = core.word(frame + 28)?;
    if state & (1 << 24) == 0 {
        let text = "Jump to an address without Thumb bit: wrong function pointer";
        return Ok(Some(text.into()));
    }
    if matches!(place >> 28, 4 | 5 | 10..) {
        return Ok(Some(format!(
            "Code runs from {place:#010x}, where no code is allowed"
        )));
    }
    let Ok(instruction) = core.word(place) else {
        return Ok(Some(format!(
            "Code runs from {place:#010x}, where nothing answers"
        )));
    };
    // The processor saves 32 bytes, and 4 more to align the stack.
    let stack = frame + 32 + (state >> 9 & 1) * 4;
    Ok(Some(match access(instruction, registers, stack) {
        Some((address, size)) if address % size != 0 => {
            format!("Access to {address:#010x}, which is not aligned")
        }
        Some((address, _)) => {
            format!("Access to the address {address:#010x}, where nothing answers")
        }
        None => "Unknown instruction: the program counter is in data".into(),
    }))
}

/// The address and the size that a 16-bit instruction reads or writes.
fn access(instruction: u32, registers: [u32; 8], stack: u32) -> Option<(u32, u32)> {
    let field = |position: u32| registers[(instruction >> position & 7) as usize];
    let offset = instruction >> 6 & 0x1F;
    let sum = |base: u32, offset: u32| base.wrapping_add(offset);
    Some(match instruction >> 11 & 0x1F {
        0b01010 | 0b01011 => {
            let size = match instruction >> 9 & 7 {
                0 | 4 => 4,
                1 | 5 | 7 => 2,
                _ => 1,
            };
            (sum(field(3), field(6)), size)
        }
        0b01100 | 0b01101 => (sum(field(3), offset * 4), 4),
        0b01110 | 0b01111 => (sum(field(3), offset), 1),
        0b10000 | 0b10001 => (sum(field(3), offset * 2), 2),
        0b10010 | 0b10011 => (sum(stack, (instruction & 0xFF) * 4), 4),
        0b11000 | 0b11001 => (field(8), 4),
        // Only PUSH and POP of this group.
        0b10110 if instruction >> 9 & 3 == 2 => (stack.wrapping_sub(4), 4),
        0b10111 if instruction >> 9 & 3 == 2 => (stack, 4),
        _ => return None,
    })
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
    add(
        hard & (1 << 31) != 0,
        "A breakpoint was reached inside an interrupt, or while interrupts were locked. \
         That is not possible while the radio is kept alive. Remove this breakpoint, or \
         switch off to keep the radio alive",
    );
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_an_instruction_uses() {
        let registers = [0, 0x100, 0x0800_0586, 7, 0, 0, 0, 0];
        let of = |instruction| access(instruction, registers, 0x2000_1000);
        // ldmia r2!, {r1}
        assert_eq!(of(0xCA02), Some((0x0800_0586, 4)));
        // str r0, [r1, #8], ldrh r0, [r1, #2] and ldrb r0, [r1, r3]
        assert_eq!(of(0x6088), Some((0x108, 4)));
        assert_eq!(of(0x8848), Some((0x102, 2)));
        assert_eq!(of(0x5CC8), Some((0x107, 1)));
        // push {r4, lr}, pop {r4, pc} and udf
        assert_eq!(of(0xB510), Some((0x2000_0FFC, 4)));
        assert_eq!(of(0xBD10), Some((0x2000_1000, 4)));
        assert_eq!(of(0xDE00), None);
    }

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
