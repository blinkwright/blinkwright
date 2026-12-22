//! Where the systems put the registers of a thread that waits.

use std::collections::HashMap;

use probe::Architecture;
use symbols::{Context, Program, register};

use super::Reader;

/// What the hardware of an Arm core saves: `r0` to `r3`, `r12`, `lr`, `pc` and
/// `xpsr`. With the floating point unit, 18 words more.
const ARM_FRAME: u32 = 32;
const ARM_FLOATS: u32 = 72;

/// The registers of a thread that waits.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Saved {
    pub registers: HashMap<u16, u32>,
    /// Where its stack ends now, with everything that was saved there.
    pub stack: u32,
    /// The address is the one after a call, not the next instruction.
    pub after_call: bool,
}

impl Saved {
    pub fn unwind(&self, program: &Program, context: &mut dyn Context) -> Vec<symbols::Frame> {
        program.unwind_saved(&self.registers, !self.after_call, context)
    }

    fn set(&mut self, number: u16, value: u32) {
        self.registers.insert(number, value);
    }

    /// Registers that follow each other in the memory.
    fn take(&mut self, numbers: impl IntoIterator<Item = u16>, from: u32, reader: &mut Reader) {
        for (address, number) in (from..).step_by(4).zip(numbers) {
            if let Some(value) = reader.word(address) {
                self.set(number, value);
            }
        }
    }

    /// What the hardware of an Arm core has saved at `frame`.
    pub fn take_arm_frame(
        &mut self,
        frame: u32,
        has_floats: bool,
        reader: &mut Reader,
    ) -> Option<()> {
        self.take([0, 1, 2, 3, 12, 14, 15], frame, reader);
        let status = reader.word(frame + 28)?;
        let floats = if has_floats { ARM_FLOATS } else { 0 };
        // The stack of a function starts at a multiple of 8.
        let padding = status >> 9 & 1;
        self.set(register::SP, frame + ARM_FRAME + floats + padding * 4);
        Some(())
    }
}

/// FreeRTOS on all supported cores. `top` is where the stack of the task ends.
pub(super) fn freertos(top: u32, is_m33: bool, reader: &mut Reader) -> Option<Saved> {
    match reader.program.architecture() {
        symbols::Architecture::Arm => freertos_arm(top, is_m33, reader),
        symbols::Architecture::RiscV => esp_riscv(top, reader),
        symbols::Architecture::Xtensa => esp_xtensa(top, reader),
    }
}

/// A value that means the end of an interrupt, with the thread's own stack.
fn is_return_code(value: u32) -> bool {
    value >> 8 == 0x00FF_FFFF && value & 0b100 != 0
}

fn freertos_arm(top: u32, is_m33: bool, reader: &mut Reader) -> Option<Saved> {
    let mut saved = Saved {
        stack: top,
        ..Saved::default()
    };
    // Ports for cores without floating point save only `r4` to `r11`. The
    // others add the return code behind them, and those for Cortex-M33 put it
    // and the limit of the stack before them.
    let code = |index: u32, reader: &mut Reader| {
        let word = reader.word(top + index * 4)?;
        is_return_code(word).then_some(word)
    };
    let (first, code, mut frame) = if is_m33 {
        match (code(1, reader), code(2, reader)) {
            (Some(code), _) => (2, Some(code), 10),
            (None, code) => (3, code, 11),
        }
    } else {
        match code(8, reader) {
            Some(code) => (0, Some(code), 9),
            None => (0, None, 8),
        }
    };
    saved.take(4..12, top + first * 4, reader);
    let has_floats = code.is_some_and(|code| code & 0x10 == 0);
    if has_floats {
        saved.take((16..32).map(|n| register::S0 + n), top + frame * 4, reader);
        frame += 16;
    }
    saved.take_arm_frame(top + frame * 4, has_floats, reader)?;
    Some(saved)
}

/// ThreadX puts the return code first, then `s16` to `s31` if the thread has
/// used them, and `r4` to `r11`. Only its ports for Arm are known here.
pub(super) fn threadx(top: u32, reader: &mut Reader) -> Option<Saved> {
    if reader.program.architecture() != symbols::Architecture::Arm {
        return None;
    }
    let mut saved = Saved {
        stack: top,
        ..Saved::default()
    };
    let code = reader.word(top).filter(|code| is_return_code(*code))?;
    let has_floats = code & 0x10 == 0;
    let mut next = top + 4;
    if has_floats {
        saved.take((16..32).map(|n| register::S0 + n), next, reader);
        next += 64;
    }
    // The small cores cannot save all of them at once.
    if reader.core.is_baseline() {
        saved.take((8..12).chain(4..8), next, reader);
    } else {
        saved.take(4..12, next, reader);
    }
    saved.take_arm_frame(next + 32, has_floats, reader)?;
    Some(saved)
}

/// The structure `RvExcFrame` of ESP-IDF.
fn esp_riscv(top: u32, reader: &mut Reader) -> Option<Saved> {
    const PC: [u16; 1] = [register::OWN_PC];
    /// Without `zero`, in the order of their numbers.
    const REGISTERS: std::ops::Range<u16> = 1..32;
    let mut saved = Saved {
        stack: top,
        ..Saved::default()
    };
    saved.take(PC.into_iter().chain(REGISTERS), top, reader);
    saved.registers.contains_key(&2).then_some(saved)
}

/// `XtExcFrame` or `XtSolFrame` of ESP-IDF. The first word tells which.
fn esp_xtensa(top: u32, reader: &mut Reader) -> Option<Saved> {
    const PC: u32 = 4;
    const A0: u32 = 12;
    let mut saved = Saved {
        stack: top,
        ..Saved::default()
    };
    let pc = reader.word(top + PC)?;
    if reader.word(top)? != 0 {
        // An interrupt was faster than the task.
        saved.set(register::OWN_PC, pc);
        saved.take(0..16, top + A0, reader);
        return Some(saved);
    }
    // The task has called this function to wait. The second instruction is
    // behind the change of the registers.
    let function = reader.program.symbol("vPortYield")?;
    saved.set(register::OWN_PC, function + 3);
    saved.set(0, pc);
    saved.set(1, top);
    Some(saved)
}

/// Zephyr keeps a part of the registers in the description of the thread.
pub(super) fn zephyr(thread: &str, core: Architecture, reader: &mut Reader) -> Option<Saved> {
    // On newer versions for all chips, and always on some.
    let handle = reader.pointer(&format!("{thread}->switch_handle"));
    let handle = handle.filter(|handle| *handle != 0);
    match core {
        Architecture::Arm => match handle {
            Some(handle) => zephyr_arm_switch(handle, reader),
            None => zephyr_arm(thread, reader),
        },
        Architecture::RiscV => {
            let mut saved = Saved {
                after_call: true,
                ..Saved::default()
            };
            let names = (1..=2).chain(8..=9).chain(18..=27);
            for number in names {
                let name = symbols::RISCV[usize::from(number)];
                if let Some(value) = reader.pointer(&format!("{thread}->callee_saved.{name}")) {
                    saved.set(number, value);
                }
            }
            saved.stack = *saved.registers.get(&2)?;
            saved.set(register::OWN_PC, *saved.registers.get(&1)?);
            Some(saved)
        }
        Architecture::Xtensa => zephyr_xtensa(handle?, reader),
    }
}

fn zephyr_arm(thread: &str, reader: &mut Reader) -> Option<Saved> {
    let frame = reader.pointer(&format!("{thread}->callee_saved.psp"))?;
    let mut saved = Saved {
        stack: frame,
        ..Saved::default()
    };
    let first = reader.address(&format!("{thread}->callee_saved.v1"))?;
    saved.take(4..12, first, reader);
    // The lowest byte of the return code, if the system keeps it.
    let code = reader.number(&format!("{thread}->arch.mode_exc_return"));
    let has_floats = code.is_some_and(|code| code != 0 && code & 0x10 == 0);
    if has_floats && let Some(floats) = reader.address(&format!("{thread}->arch.preempt_float")) {
        saved.take((16..32).map(|n| register::S0 + n), floats, reader);
    }
    saved.take_arm_frame(frame, has_floats, reader)?;
    Some(saved)
}

/// The own frame of Zephyr, without help of the hardware.
fn zephyr_arm_switch(handle: u32, reader: &mut Reader) -> Option<Saved> {
    let mut saved = Saved {
        stack: handle,
        ..Saved::default()
    };
    let plain = format!("((struct z_frame *){handle:#x})->");
    let flag = reader.number(&format!("{plain}have_fpu"));
    let frame = match flag {
        Some(1..) => format!("((struct z_frame_fpu *){handle:#x})->"),
        _ => plain,
    };
    let first = reader.address(&format!("{frame}u.sw.r0"))?;
    saved.take((0..13).chain([14, 15]), first, reader);
    if matches!(flag, Some(1..)) {
        let floats = reader.address(&format!("{frame}s_regs"))?;
        saved.take((0..32).map(|n| register::S0 + n), floats, reader);
    }
    let status = reader.pointer(&format!("{frame}u.sw.apsr"))?;
    // The place that the hardware would have left free.
    let padding = status >> 9 & 1;
    saved.set(register::SP, first + 15 * 4 + padding * 4);
    Some(saved)
}

/// `struct xtensa_irq_base_save_area`, with the stack of the thread above it.
fn zephyr_xtensa(handle: u32, reader: &mut Reader) -> Option<Saved> {
    let start = reader.word(handle)?;
    let area = format!("((_xtensa_irq_bsa_t *){start:#x})");
    let mut saved = Saved {
        stack: handle,
        ..Saved::default()
    };
    for (number, name) in [(0, "a0"), (2, "a2"), (3, "a3"), (register::OWN_PC, "pc")] {
        saved.set(number, reader.pointer(&format!("{area}->{name}"))?);
    }
    saved.set(1, start + reader.size(&format!("*{area}"))?);
    Some(saved)
}
