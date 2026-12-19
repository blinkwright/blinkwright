//! Control of an Arm Cortex-M core through its debug registers.
//!
//! Every probe that can read and write memory can use this. The registers are
//! described in the Armv7-M and Armv8-M architecture manuals.

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::{Error, Halt, Result};

const DFSR: u32 = 0xE000_ED30;
const AIRCR: u32 = 0xE000_ED0C;
const DHCSR: u32 = 0xE000_EDF0;
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const FP_CTRL: u32 = 0xE000_2000;
const FP_COMP0: u32 = 0xE000_2008;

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
const VC_HARDERR: u32 = 1 << 10;
/// Enables the watchpoint and trace units.
const TRCENA: u32 = 1 << 24;
const SYSRESETREQ: u32 = 0x05FA_0004;

const TIMEOUT: Duration = Duration::from_millis(500);

/// A core register. The value is the selector that Arm defines for `DCRSR`,
/// which SEGGER's library uses too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Register(pub u8);

impl Register {
    pub const SP: Self = Self(13);
    pub const LR: Self = Self(14);
    pub const PC: Self = Self(15);
    pub const XPSR: Self = Self(16);
    pub const MSP: Self = Self(17);
    pub const PSP: Self = Self(18);

    /// The registers shown to the user, in order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..=18).map(Self)
    }

    /// Register `s0` to `s31` of the floating point unit.
    pub fn float(number: u8) -> Self {
        Self(0x40 + number)
    }

    pub fn name(self) -> String {
        match self.0 {
            13 => "sp".into(),
            14 => "lr".into(),
            15 => "pc".into(),
            16 => "xpsr".into(),
            17 => "msp".into(),
            18 => "psp".into(),
            0x21 => "fpscr".into(),
            number @ 0x40..=0x5F => format!("s{}", number - 0x40),
            number => format!("r{number}"),
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        Self::all()
            .chain([Self(0x21)])
            .chain((0..32).map(Self::float))
            .find(|register| register.name() == name)
    }
}

/// The part of a probe that this module needs.
pub trait Words {
    fn read_word(&mut self, address: u32) -> Result<u32>;
    fn write_word(&mut self, address: u32, value: u32) -> Result<()>;
}

/// Allows halting, and stops the core when a hard fault happens.
pub fn enable(target: &mut impl Words) -> Result<()> {
    let status = target.read_word(DHCSR)?;
    if status & C_DEBUGEN == 0 {
        target.write_word(DHCSR, DBGKEY | C_DEBUGEN)?;
    }
    let control = target.read_word(DEMCR)?;
    target.write_word(DEMCR, control | TRCENA | VC_HARDERR)?;
    target.write_word(FP_CTRL, 0b11)
}

/// Gives the chip back as if no debugger had been there.
pub fn release(target: &mut impl Words) -> Result<()> {
    for index in 0..breakpoint_limit(target)? {
        target.write_word(comparator(index), 0)?;
    }
    let control = target.read_word(DEMCR)?;
    target.write_word(DEMCR, control & !(VC_HARDERR | VC_CORERESET))?;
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

pub fn step(target: &mut impl Words) -> Result<()> {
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
    let start = Instant::now();
    let mut was_reset = false;
    loop {
        thread::sleep(Duration::from_millis(2));
        if let Ok(status) = target.read_word(DHCSR) {
            was_reset |= status & S_RESET_ST != 0;
            if was_reset && status & S_HALT != 0 {
                break;
            }
        }
        if start.elapsed() > TIMEOUT {
            return Err(Error::Target("no halt after the reset".into()));
        }
    }
    target.write_word(DEMCR, control & !VC_CORERESET)?;
    clear_reasons(target)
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

pub fn set_breakpoint(target: &mut impl Words, address: u32) -> Result<()> {
    let value = breakpoint_value(target, address)?;
    let mut free = None;
    for index in 0..breakpoint_limit(target)? {
        let current = target.read_word(comparator(index))?;
        if current == value {
            return Ok(());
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
    let value = breakpoint_value(target, address)?;
    for index in 0..breakpoint_limit(target)? {
        if target.read_word(comparator(index))? == value {
            target.write_word(comparator(index), 0)?;
        }
    }
    Ok(())
}

fn comparator(index: usize) -> u32 {
    FP_COMP0 + 4 * index as u32
}

fn breakpoint_value(target: &mut impl Words, address: u32) -> Result<u32> {
    let version = target.read_word(FP_CTRL)? >> 28;
    if version > 0 {
        return Ok(address & !1 | 1);
    }
    // The first version compares words, and covers only the code region.
    if address >= 0x2000_0000 {
        return Err(Error::Target(format!(
            "this core has no hardware breakpoints at {address:#010x}, only in flash"
        )));
    }
    let half = if address & 2 == 0 { 0b01 } else { 0b10 };
    Ok(half << 30 | address & 0x1FFF_FFFC | 1)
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

    /// Debug registers of a core, as the manual describes them.
    struct Core {
        words: HashMap<u32, u32>,
        registers: HashMap<u32, u32>,
        log: Vec<(u32, u32)>,
    }

    impl Core {
        /// Six comparators on version 1, eight on version 2.
        fn new(version: u32) -> Self {
            let units = if version == 0 { 6 } else { 8 };
            Self {
                words: HashMap::from([(FP_CTRL, version << 28 | units << 4)]),
                registers: HashMap::new(),
                log: Vec::new(),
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
        assert_eq!(old.words[&comparator(0)], 0x4800_0125);
        assert_eq!(old.words[&comparator(1)], 0x8800_0125);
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
    fn register_names_match_both_ways() {
        for name in ["r0", "r12", "sp", "pc", "xpsr", "s31", "fpscr"] {
            assert_eq!(Register::from_name(name).unwrap().name(), name);
        }
        assert_eq!(Register::from_name("r99"), None);
    }
}
