//! Control of an Arm Cortex-M core through its debug registers.
//!
//! Every probe that can read and write memory can use this. The registers are
//! described in the Armv7-M and Armv8-M architecture manuals.

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::{Access, Error, Halt, Register, Result, Watchpoint, WatchpointLimits};

const CPUID: u32 = 0xE000_ED00;
const DFSR: u32 = 0xE000_ED30;
const AIRCR: u32 = 0xE000_ED0C;
const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const FP_CTRL: u32 = 0xE000_2000;
const FP_COMP0: u32 = 0xE000_2008;

const DWT_CTRL: u32 = 0xE000_1000;
/// Comparator, mask and function of the first unit. The next follow after 16
/// bytes.
pub(crate) const DWT_COMP0: u32 = 0xE000_1020;

const DBGKEY: u32 = 0xA05F << 16;
const C_DEBUGEN: u32 = 1;
const C_HALT: u32 = 1 << 1;
const C_STEP: u32 = 1 << 2;
const C_MASKINTS: u32 = 1 << 3;
const S_REGRDY: u32 = 1 << 16;
const S_HALT: u32 = 1 << 17;
const S_RESET_ST: u32 = 1 << 25;
const DCRSR_WRITE: u32 = 1 << 16;
const VC_CORERESET: u32 = 1;
/// Stop at wrong memory accesses, states and divisions, and at every hard fault.
/// A missing floating point unit is left out, because some systems switch it on
/// in that handler. A small core has only the last one and ignores the others.
const VC_FAULTS: u32 = 1 << 4 | 1 << 6 | 1 << 7 | 1 << 8 | 1 << 10;
/// Enables the watchpoint and trace units.
const TRCENA: u32 = 1 << 24;
const SYSRESETREQ: u32 = 0x05FA_0004;

/// The unit has seen an access. Reading clears this bit.
const DWT_MATCHED: u32 = 1 << 24;
/// What an Armv8-M unit can do. Zero on older cores.
const DWT_ID: u32 = 0x1F << 27;
/// Armv7-M allows more, but no variable needs it.
const LARGEST_WATCHPOINT: u32 = 1 << 15;

const TIMEOUT: Duration = Duration::from_millis(500);

/// The part of a probe that this module needs.
pub trait Words {
    fn read_word(&mut self, address: u32) -> Result<u32>;
    fn write_word(&mut self, address: u32, value: u32) -> Result<()>;

    /// The same place up to `count` times, as fast as the probe can.
    fn read_again(&mut self, address: u32, _count: usize) -> Result<Vec<u32>> {
        self.read_word(address).map(|word| vec![word])
    }

    /// The same word up to `count` times, as fast as the probe can.
    fn write_again(&mut self, address: u32, value: u32, count: usize) -> Result<()> {
        (0..count.min(10)).try_for_each(|_| self.write_word(address, value))
    }
}

/// Whether the core has a floating point unit.
pub fn has_floats(probe: &mut dyn crate::Probe) -> bool {
    const MVFR0: u32 = 0xE000_EF40;
    probe.read_u32(MVFR0).is_ok_and(|value| value != 0)
}

/// Removes what stops the core and was set by a debugger that ended without a
/// farewell, for example because its cable was pulled out. The program would
/// stop at once, and nobody could tell why.
pub fn clear_left_over(target: &mut impl Words) -> Result<()> {
    let control = target.read_word(DEMCR)?;
    if control & TRCENA == 0 {
        // Without it, the unit cannot be read or written.
        target.write_word(DEMCR, control | TRCENA)?;
    }
    let clear = |target: &mut _, address, used: u32| {
        if Words::read_word(target, address)? & used == 0 {
            return Ok(());
        }
        Words::write_word(target, address, 0)
    };
    for index in 0..breakpoint_limit(target)? {
        clear(target, comparator(index), 1)?;
    }
    for index in 0..watchpoint_limits(target)?.count {
        clear(target, watch_unit(index) + 8, 0xF)?;
    }
    Ok(())
}

/// Allows halting, and stops the core when it crashes.
pub fn enable(target: &mut impl Words) -> Result<()> {
    clear_left_over(target)?;
    join(target)
}

/// The same beside another debugger, whose breakpoints stay.
pub fn join(target: &mut impl Words) -> Result<()> {
    let status = target.read_word(DHCSR)?;
    if status & C_DEBUGEN == 0 {
        target.write_word(DHCSR, DBGKEY | C_DEBUGEN)?;
    }
    catch_faults(target)?;
    target.write_word(FP_CTRL, 0b11)
}

pub fn catch_faults(target: &mut impl Words) -> Result<()> {
    let control = target.read_word(DEMCR)?;
    target.write_word(DEMCR, control | TRCENA | VC_FAULTS)
}

/// The program handles its faults itself again.
pub fn release_faults(target: &mut impl Words) -> Result<()> {
    let control = target.read_word(DEMCR)?;
    target.write_word(DEMCR, control & !(VC_FAULTS | VC_CORERESET))
}

/// Gives the chip back as if no debugger had been there.
pub fn release(target: &mut impl Words) -> Result<()> {
    for index in 0..breakpoint_limit(target)? {
        target.write_word(comparator(index), 0)?;
    }
    for index in 0..watchpoint_limits(target)?.count {
        target.write_word(watch_unit(index) + 8, 0)?;
    }
    release_faults(target)?;
    // Without C_HALT the core continues.
    target.write_word(DHCSR, DBGKEY | C_DEBUGEN)?;
    target.write_word(DHCSR, DBGKEY)
}

pub fn halted(target: &mut impl Words) -> Result<Option<Halt>> {
    if target.read_word(DHCSR)? & S_HALT == 0 {
        return Ok(None);
    }
    let reason = target.read_word(DFSR)?;
    Ok(Some(if reason & (1 << 3) != 0 {
        Halt::Fault
    } else if reason & (1 << 2) != 0 {
        Halt::Watchpoint
    } else if reason & (1 << 1) != 0 {
        Halt::Breakpoint
    } else {
        Halt::Request
    }))
}

pub fn halt(target: &mut impl Words) -> Result<()> {
    if target.read_word(DHCSR)? & S_HALT != 0 {
        return Ok(());
    }
    clear_reasons(target)?;
    target.write_word(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)?;
    wait(target, DHCSR, S_HALT, "the core does not halt").map(|_| ())
}

pub fn run(target: &mut impl Words) -> Result<()> {
    clear_reasons(target)?;
    target.write_word(DHCSR, DBGKEY | C_DEBUGEN)
}

/// Where an exception finds the address to go back to, from its stack pointer.
const RETURN_ADDRESS: u32 = 6 * 4;
const EXCEPTION: u32 = 0x1FF;
/// The first exception that is no fault and no call of the program.
const PENDSV: u32 = 14;

pub fn step(target: &mut impl Words) -> Result<()> {
    if !enters_masked_interrupts(target.read_word(CPUID)?) {
        return step_once(target);
    }
    let (pc, before) = place(target)?;
    step_once(target)?;
    let (_, now) = place(target)?;
    // An instruction can also end one exception and go to the next.
    if now == before || now < PENDSV || return_address(target)? != pc {
        return Ok(());
    }
    if finish_interrupt(target, pc)? && place(target)? == (pc, before) {
        return step_once(target);
    }
    Ok(())
}

/// The first Cortex-M7 (r0p0 and r0p1, as in an STM32F746) enter an interrupt
/// that was waiting when they halted, although the debugger masks it. The
/// program then comes back to the same instruction, and to a breakpoint there
/// for ever.
fn enters_masked_interrupts(cpuid: u32) -> bool {
    let (part, variant, revision) = (cpuid >> 4 & 0xFFF, cpuid >> 20 & 0xF, cpuid & 0xF);
    part == 0xC27 && variant == 0 && revision < 2
}

/// The next instruction, and the number of the exception around it.
fn place(target: &mut impl Words) -> Result<(u32, u32)> {
    let pc = read_register(target, Register::PC)?;
    Ok((pc, read_register(target, Register::XPSR)? & EXCEPTION))
}

/// Only at the start of an exception.
fn return_address(target: &mut impl Words) -> Result<u32> {
    let uses_process_stack = read_register(target, Register::LR)? & 4 != 0;
    let pointer = if uses_process_stack {
        Register::PSP
    } else {
        Register::MSP
    };
    let stack = read_register(target, pointer)?;
    target.read_word(stack.wrapping_add(RETURN_ADDRESS))
}

/// Runs the interrupt until it goes back to `pc`, and keeps all others out.
/// Returns false if there is no breakpoint left for this.
fn finish_interrupt(target: &mut impl Words, pc: u32) -> Result<bool> {
    if set_breakpoint(target, pc).is_err() {
        return Ok(false);
    }
    let masked = DBGKEY | C_DEBUGEN | C_MASKINTS;
    let result = clear_reasons(target)
        .and_then(|()| target.write_word(DHCSR, masked | C_HALT))
        .and_then(|()| target.write_word(DHCSR, masked));
    let ended = wait(target, DHCSR, S_HALT, "the interrupt does not end");
    if ended.is_err() {
        // It can wait for another one. Then the user sees where it stands.
        target.write_word(DHCSR, masked | C_HALT)?;
        wait(target, DHCSR, S_HALT, "the core does not halt")?;
        target.write_word(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)?;
    }
    clear_breakpoint(target, pc)?;
    result.map(|()| ended.is_ok())
}

fn step_once(target: &mut impl Words) -> Result<()> {
    clear_reasons(target)?;
    // Interrupts may only be masked while the core is halted.
    let masked = DBGKEY | C_DEBUGEN | C_MASKINTS;
    target.write_word(DHCSR, masked | C_HALT)?;
    target.write_word(DHCSR, masked | C_STEP)?;
    wait(target, DHCSR, S_HALT, "the core does not finish a step")?;
    target.write_word(DHCSR, DBGKEY | C_DEBUGEN | C_HALT)
}

pub fn reset_and_halt(target: &mut impl Words) -> Result<()> {
    halt(target)?;
    let control = target.read_word(DEMCR)?;
    target.write_word(DEMCR, control | VC_CORERESET)?;
    // Reading the status clears the flag of an earlier reset.
    target.read_word(DHCSR)?;
    // The chip can lose the connection for a moment during its reset.
    target.write_word(AIRCR, SYSRESETREQ).ok();
    wait_for_start(target, false)?;
    target.write_word(DEMCR, control & !VC_CORERESET)?;
    clear_reasons(target)
}

/// Waits until the core halts before its first instruction, which it was told
/// before its reset. `in_reset` says that it cannot be halted for another reason.
pub fn wait_for_start(target: &mut impl Words, in_reset: bool) -> Result<()> {
    let start = Instant::now();
    let mut was_reset = in_reset;
    loop {
        // Without an answer, it is not there yet.
        if let Ok(status) = target.read_word(DHCSR) {
            was_reset |= status & S_RESET_ST != 0;
            if was_reset && status & S_HALT != 0 {
                return Ok(());
            }
        }
        if start.elapsed() > TIMEOUT {
            return Err(Error::Target("no halt after the reset".into()));
        }
        thread::sleep(Duration::from_millis(2));
    }
}

pub fn read_register(target: &mut impl Words, register: Register) -> Result<u32> {
    target.write_word(DCRSR, register.0.into())?;
    wait(target, DHCSR, S_REGRDY, "the core gives no register")?;
    target.read_word(DCRDR)
}

pub fn write_register(target: &mut impl Words, register: Register, value: u32) -> Result<()> {
    target.write_word(DCRDR, value)?;
    target.write_word(DCRSR, DCRSR_WRITE | u32::from(register.0))?;
    wait(target, DHCSR, S_REGRDY, "the core takes no register").map(|_| ())
}

pub fn breakpoint_limit(target: &mut impl Words) -> Result<usize> {
    let control = target.read_word(FP_CTRL)?;
    Ok(((control >> 4 & 0xF) | (control >> 8 & 0x70)) as usize)
}

/// Two breakpoints in the same word share a comparator. With one each, only the
/// first of them would stop the core.
pub fn set_breakpoint(target: &mut impl Words, address: u32) -> Result<()> {
    let (value, halves) = breakpoint_value(target, address)?;
    let mut free = None;
    for index in 0..breakpoint_limit(target)? {
        let current = target.read_word(comparator(index))?;
        if is_same_word(current, value, halves) {
            return target.write_word(comparator(index), current | value);
        }
        if current & 1 == 0 && free.is_none() {
            free = Some(index);
        }
    }
    let Some(index) = free else {
        return Err(Error::Target("all hardware breakpoints are in use".into()));
    };
    target.write_word(comparator(index), value)
}

pub fn clear_breakpoint(target: &mut impl Words, address: u32) -> Result<()> {
    let (value, halves) = breakpoint_value(target, address)?;
    for index in 0..breakpoint_limit(target)? {
        let current = target.read_word(comparator(index))?;
        if is_same_word(current, value, halves) {
            let rest = current & !(value & halves);
            let rest = if rest & halves == 0 { 0 } else { rest };
            target.write_word(comparator(index), rest)?;
        }
    }
    Ok(())
}

fn is_same_word(current: u32, value: u32, halves: u32) -> bool {
    current & 1 == 1 && current & !halves == value & !halves
}

fn comparator(index: usize) -> u32 {
    FP_COMP0 + 4 * index as u32
}

/// What a comparator needs, and which bits of it choose the halves of a word.
fn breakpoint_value(target: &mut impl Words, address: u32) -> Result<(u32, u32)> {
    let version = target.read_word(FP_CTRL)? >> 28;
    if version > 0 {
        return Ok((address & !1 | 1, 0));
    }
    // The first version compares words, and covers only the code region.
    if address >= 0x2000_0000 {
        return Err(Error::Target(format!(
            "this core has no hardware breakpoints at {address:#010x}, only in flash"
        )));
    }
    let half = if address & 2 == 0 { 0b01 } else { 0b10 };
    Ok((half << 30 | address & 0x1FFF_FFFC | 1, 0b11 << 30))
}

fn watch_unit(index: usize) -> u32 {
    DWT_COMP0 + 16 * index as u32
}

fn is_armv8(target: &mut impl Words) -> Result<bool> {
    Ok(target.read_word(watch_unit(0) + 8)? & DWT_ID != 0)
}

pub fn watchpoint_limits(target: &mut impl Words) -> Result<WatchpointLimits> {
    let count = (target.read_word(DWT_CTRL)? >> 28) as usize;
    let size = if count > 0 && is_armv8(target)? {
        4
    } else {
        LARGEST_WATCHPOINT
    };
    Ok(WatchpointLimits { count, size })
}

/// The values of the mask and function registers. Armv8-M has no mask.
fn watch_values(armv8: bool, watchpoint: &Watchpoint) -> (u32, u32) {
    let size = watchpoint.size.trailing_zeros();
    if armv8 {
        let matches = match watchpoint.access {
            Access::Any => 0b0100,
            Access::Write => 0b0101,
            Access::Read => 0b0110,
        };
        // Halt the core when it happens.
        let action = 0b01 << 4;
        return (0, size << 10 | action | matches);
    }
    let function = match watchpoint.access {
        Access::Read => 0b0101,
        Access::Write => 0b0110,
        Access::Any => 0b0111,
    };
    (size, function)
}

/// The bits of the function register that we write ourselves.
const DWT_WRITTEN: u32 = 0xC3F;

pub fn set_watchpoint(target: &mut impl Words, watchpoint: &Watchpoint) -> Result<()> {
    let armv8 = is_armv8(target)?;
    let (mask, function) = watch_values(armv8, watchpoint);
    for index in 0..watchpoint_limits(target)?.count {
        let unit = watch_unit(index);
        if target.read_word(unit + 8)? & 0x3F != 0 {
            continue;
        }
        target.write_word(unit, watchpoint.address)?;
        if !armv8 {
            target.write_word(unit + 4, mask)?;
            // Some cores support only small masks.
            if target.read_word(unit + 4)? != mask {
                return Err(Error::Target("this variable is too large to watch".into()));
            }
        }
        return target.write_word(unit + 8, function);
    }
    Err(Error::Target("all watchpoints are in use".into()))
}

pub fn clear_watchpoint(target: &mut impl Words, watchpoint: &Watchpoint) -> Result<()> {
    let armv8 = is_armv8(target)?;
    let (mask, function) = watch_values(armv8, watchpoint);
    for index in 0..watchpoint_limits(target)?.count {
        let unit = watch_unit(index);
        if target.read_word(unit)? == watchpoint.address
            && target.read_word(unit + 8)? & DWT_WRITTEN == function
            && (armv8 || target.read_word(unit + 4)? == mask)
        {
            return target.write_word(unit + 8, 0);
        }
    }
    Ok(())
}

pub fn watchpoint_hit(target: &mut impl Words) -> Result<Option<u32>> {
    let mut hit = None;
    // All of them, because reading clears the old ones.
    for index in 0..watchpoint_limits(target)?.count {
        let function = target.read_word(watch_unit(index) + 8)?;
        // Others only record accesses, and these match too.
        let halts = matches!(function & 0x3F, 0b0101..=0b0111 | 0b01_0100..=0b01_0110);
        if function & DWT_MATCHED != 0 && halts && hit.is_none() {
            hit = Some(target.read_word(watch_unit(index))?);
        }
    }
    Ok(hit)
}

fn clear_reasons(target: &mut impl Words) -> Result<()> {
    target.write_word(DFSR, 0x1F)
}

fn wait(target: &mut impl Words, address: u32, mask: u32, problem: &str) -> Result<u32> {
    let start = Instant::now();
    loop {
        let value = target.read_word(address)?;
        if value & mask == mask {
            return Ok(value);
        }
        if start.elapsed() > TIMEOUT {
            return Err(Error::Target(problem.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::Architecture;

    #[test]
    fn removes_what_another_debugger_left() {
        let mut core = Core::new(0);
        let watched = watch_unit(1) + 8;
        core.words.extend([
            (DWT_CTRL, 4 << 28),
            (watched, 6),
            (comparator(2), 0x4800_0101),
        ]);
        enable(&mut core).unwrap();
        assert_eq!((core.words[&watched], core.words[&comparator(2)]), (0, 0));
        let place = |address| core.log.iter().position(|(one, _)| *one == address);
        assert!(place(watched) < place(DHCSR), "or the core stops at once");
        assert!(place(comparator(0)).is_none(), "nothing was there");
    }

    /// Debug registers of a core, as the manual describes them.
    struct Core {
        words: HashMap<u32, u32>,
        registers: HashMap<u32, u32>,
        log: Vec<(u32, u32)>,
        /// The handler of an interrupt that the next step enters.
        waiting: Option<u32>,
    }

    impl Core {
        fn go_on(&mut self, steps: bool) {
            const STACK: u32 = 0x2000_0F00;
            let pc = self.registers.get(&15).copied().unwrap_or(0);
            if let Some(handler) = self.waiting.take_if(|_| steps) {
                self.words.insert(STACK + RETURN_ADDRESS, pc);
                self.registers
                    .extend([(14, 0xFFFF_FFF9), (15, handler), (16, 44), (17, STACK)]);
            } else if steps {
                self.registers.insert(15, pc + 2);
            } else if self.registers.get(&16) == Some(&44) {
                // The interrupt ends, and the breakpoint halts.
                let back = self.words[&(STACK + RETURN_ADDRESS)];
                self.registers.extend([(15, back), (16, 0)]);
                self.words.insert(DHCSR, S_REGRDY | S_HALT);
            }
        }

        /// Six comparators on version 1, eight on version 2.
        fn new(version: u32) -> Self {
            let units = if version == 0 { 6 } else { 8 };
            Self {
                words: HashMap::from([(FP_CTRL, version << 28 | units << 4)]),
                registers: HashMap::new(),
                log: Vec::new(),
                waiting: None,
            }
        }
    }

    impl Words for Core {
        fn read_word(&mut self, address: u32) -> Result<u32> {
            Ok(self.words.get(&address).copied().unwrap_or(0))
        }

        fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
            self.log.push((address, value));
            match address {
                DHCSR => {
                    assert_eq!(value >> 16, 0xA05F, "writes need the key");
                    let halt = value & (C_HALT | C_STEP) != 0;
                    let status = S_REGRDY | if halt { S_HALT } else { 0 };
                    self.words.insert(DHCSR, status | value & 0xF);
                    if value & C_HALT == 0 {
                        self.go_on(value & C_STEP != 0);
                    }
                }
                DCRSR if value & DCRSR_WRITE != 0 => {
                    self.registers.insert(value & 0x7F, self.words[&DCRDR]);
                }
                DCRSR => {
                    let register = self.registers.get(&(value & 0x7F));
                    self.words.insert(DCRDR, register.copied().unwrap_or(0));
                }
                DFSR => {
                    *self.words.entry(DFSR).or_default() &= !value;
                }
                FP_CTRL => {}
                AIRCR => {
                    self.words
                        .insert(DHCSR, S_REGRDY | S_HALT | S_RESET_ST | C_DEBUGEN);
                }
                _ => {
                    self.words.insert(address, value);
                }
            }
            Ok(())
        }
    }

    #[test]
    fn a_step_of_an_early_cortex_m7_does_not_end_in_an_interrupt() {
        const START: u32 = 0x0800_0102;
        const HANDLER: u32 = 0x0800_0200;
        let after = |cpuid| {
            let mut core = Core::new(1);
            core.words.insert(CPUID, cpuid);
            core.words.insert(DHCSR, S_REGRDY | S_HALT);
            core.registers.insert(15, START);
            core.waiting = Some(HANDLER);
            step(&mut core).unwrap();
            assert_eq!(breakpoints(&core), 0, "nothing is left behind");
            (core.registers[&15], core.registers.get(&16).copied())
        };
        assert_eq!(after(0x410F_C271), (START + 2, Some(0)));
        // Without the loop, to see that the core here has the fault.
        assert_eq!(after(0x411F_C272), (HANDLER, Some(44)));
    }

    fn breakpoints(core: &Core) -> usize {
        let used = (FP_COMP0..FP_COMP0 + 32).step_by(4);
        used.filter(|at| core.words.get(at).is_some_and(|value| *value != 0))
            .count()
    }

    /// Gives one answer after the other, and the last one again and again.
    struct Answers(Vec<Result<u32>>);

    impl Words for Answers {
        fn read_word(&mut self, _: u32) -> Result<u32> {
            match self.0.len() {
                1 => self.0[0].clone(),
                _ => self.0.remove(0),
            }
        }

        fn write_word(&mut self, _: u32, _: u32) -> Result<()> {
            unimplemented!()
        }
    }

    #[test]
    fn waits_until_the_core_stands_at_its_start() {
        let lost = || Err(Error::Target("no answer".into()));
        let begins = [lost(), lost(), Ok(0), Ok(0), Ok(S_HALT)];
        let mut core = Answers(begins.to_vec());
        wait_for_start(&mut core, true).unwrap();
        assert_eq!(core.0, [Ok(S_HALT)], "not before it halts");
        // Reading it clears the sign of a reset.
        let begins = [Ok(S_HALT), lost(), Ok(S_RESET_ST), Ok(S_HALT)];
        let mut core = Answers(begins.to_vec());
        wait_for_start(&mut core, false).unwrap();
        assert_eq!(core.0, [Ok(S_HALT)]);
        // It was halted before, and no reset came.
        assert!(wait_for_start(&mut Answers(vec![Ok(S_HALT)]), false).is_err());
    }

    #[test]
    fn halts_runs_and_steps() {
        let mut core = Core::new(0);
        enable(&mut core).unwrap();
        assert_eq!(halted(&mut core), Ok(None));
        halt(&mut core).unwrap();
        assert_eq!(halted(&mut core), Ok(Some(Halt::Request)));
        core.words.insert(DFSR, 1 << 1);
        assert_eq!(halted(&mut core), Ok(Some(Halt::Breakpoint)));
        step(&mut core).unwrap();
        let masked = core.log.iter().any(|(address, value)| {
            *address == DHCSR && value & 0xF == C_DEBUGEN | C_STEP | C_MASKINTS
        });
        assert!(masked, "a step must not enter an interrupt");
        run(&mut core).unwrap();
        assert_eq!(halted(&mut core), Ok(None));
        reset_and_halt(&mut core).unwrap();
        assert_eq!(core.words[&DEMCR] & VC_CORERESET, 0);
    }

    #[test]
    fn reads_and_writes_registers() {
        let mut core = Core::new(0);
        halt(&mut core).unwrap();
        write_register(&mut core, Register::PC, 0x0800_0123).unwrap();
        assert_eq!(read_register(&mut core, Register::PC), Ok(0x0800_0123));
    }

    #[test]
    fn breakpoints_use_the_format_of_each_version() {
        let mut old = Core::new(0);
        set_breakpoint(&mut old, 0x0800_0124).unwrap();
        set_breakpoint(&mut old, 0x0800_0126).unwrap();
        assert_eq!(old.words[&comparator(0)], 0xC800_0125, "both in one");
        set_breakpoint(&mut old, 0x0800_0128).unwrap();
        assert_eq!(old.words[&comparator(1)], 0x4800_0129);
        clear_breakpoint(&mut old, 0x0800_0124).unwrap();
        assert_eq!(old.words[&comparator(0)], 0x8800_0125, "the other stays");
        clear_breakpoint(&mut old, 0x0800_0126).unwrap();
        assert_eq!(old.words[&comparator(0)], 0);
        assert_eq!(old.words[&comparator(1)], 0x4800_0129);
        assert!(set_breakpoint(&mut old, 0x2000_0000).is_err());

        let mut new = Core::new(1);
        set_breakpoint(&mut new, 0x2000_0102).unwrap();
        assert_eq!(new.words[&comparator(0)], 0x2000_0103);
        clear_breakpoint(&mut new, 0x2000_0102).unwrap();
        assert_eq!(new.words[&comparator(0)], 0);
    }

    #[test]
    fn says_when_no_breakpoint_is_free() {
        let mut core = Core::new(0);
        for index in 0..6 {
            set_breakpoint(&mut core, 0x0800_0000 + index * 4).unwrap();
            // Setting the same one twice takes no second unit.
            set_breakpoint(&mut core, 0x0800_0000 + index * 4).unwrap();
        }
        assert!(set_breakpoint(&mut core, 0x0800_0100).is_err());
        clear_breakpoint(&mut core, 0x0800_0008).unwrap();
        set_breakpoint(&mut core, 0x0800_0100).unwrap();
    }

    #[test]
    fn watches_memory() {
        let variable = Watchpoint {
            address: 0x2000_0010,
            size: 4,
            access: Access::Write,
        };
        let mut old = Core::new(0);
        old.words.insert(DWT_CTRL, 4 << 28);
        assert_eq!(
            watchpoint_limits(&mut old).unwrap(),
            WatchpointLimits {
                count: 4,
                size: 1 << 15
            }
        );
        set_watchpoint(&mut old, &variable).unwrap();
        let buffer = Watchpoint {
            address: 0x2000_0100,
            size: 64,
            access: Access::Any,
        };
        set_watchpoint(&mut old, &buffer).unwrap();
        let unit = watch_unit(1);
        assert_eq!(old.words[&watch_unit(0)], 0x2000_0010);
        assert_eq!(old.words[&(watch_unit(0) + 8)], 0b0110);
        assert_eq!(old.words[&(unit + 4)], 6);
        assert_eq!(old.words[&(unit + 8)], 0b0111);
        assert_eq!(watchpoint_hit(&mut old), Ok(None));
        old.words.insert(unit + 8, DWT_MATCHED | 0b0111);
        assert_eq!(watchpoint_hit(&mut old), Ok(Some(0x2000_0100)));
        clear_watchpoint(&mut old, &buffer).unwrap();
        assert_eq!(old.words[&(unit + 8)], 0);
        assert_ne!(old.words[&(watch_unit(0) + 8)], 0);

        // Armv8-M
        let mut new = Core::new(1);
        new.words.insert(DWT_CTRL, 1 << 28);
        new.words.insert(watch_unit(0) + 8, 0x8 << 27);
        assert_eq!(watchpoint_limits(&mut new).unwrap().size, 4);
        set_watchpoint(&mut new, &variable).unwrap();
        assert_eq!(new.words[&(watch_unit(0) + 8)], 2 << 10 | 1 << 4 | 5);
        // The chip keeps the bits that it describes itself with.
        new.words
            .insert(watch_unit(0) + 8, 0x8 << 27 | 2 << 10 | 1 << 4 | 5);
        assert!(set_watchpoint(&mut new, &buffer).is_err());
    }

    #[test]
    fn register_names_match_both_ways() {
        for name in ["r0", "r12", "sp", "pc", "xpsr", "s31", "fpscr"] {
            assert_eq!(Architecture::Arm.register(name).unwrap().name(), name);
        }
        assert_eq!(Architecture::Arm.register("r99"), None);
    }
}
