//! What differs between the cores: registers, and how functions call others.

use crate::{Context, register};

/// The instruction set of a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Architecture {
    #[default]
    Arm,
    /// ESP32-C, H and P.
    RiscV,
    /// ESP32, ESP32-S2 and S3.
    Xtensa,
}

impl Architecture {
    /// How many general registers DWARF numbers from 0.
    pub(crate) fn general(self) -> u16 {
        match self {
            Self::RiscV => 32,
            Self::Arm | Self::Xtensa => 16,
        }
    }

    pub fn sp(self) -> u16 {
        match self {
            Self::Arm => register::SP,
            Self::RiscV => 2,
            Self::Xtensa => 1,
        }
    }

    /// The register with the return address.
    pub fn link(self) -> u16 {
        match self {
            Self::Arm => register::LR,
            Self::RiscV => 1,
            Self::Xtensa => 0,
        }
    }

    pub fn pc(self) -> u16 {
        match self {
            Self::Arm => register::PC,
            // DWARF has no number for it.
            Self::RiscV | Self::Xtensa => register::OWN_PC,
        }
    }

    /// Arm marks addresses of functions with the lowest bit.
    pub fn code(self, address: u32) -> u32 {
        match self {
            Self::Arm | Self::RiscV => address & !1,
            Self::Xtensa => address,
        }
    }

    /// Any function may change these without saving them.
    pub(crate) fn is_scratch(self, number: u16) -> bool {
        match self {
            Self::Arm => matches!(number, 0..=3 | 12),
            Self::RiscV => matches!(number, 5..=7 | 10..=17 | 28..=31),
            Self::Xtensa => number >= 8,
        }
    }

    /// The number of a register with the name that programmers use.
    pub fn register(self, name: &str) -> Option<u16> {
        match name {
            "sp" => return Some(self.sp()),
            "pc" => return Some(self.pc()),
            "lr" => return Some(self.link()),
            _ => {}
        }
        let (letter, number) = name.split_at_checked(1)?;
        let number: u16 = number.parse().ok()?;
        match (self, letter) {
            (Self::Arm, "r") | (Self::Xtensa, "a") if number < 16 => Some(number),
            (Self::RiscV, "x") if number < 32 => Some(number),
            (Self::RiscV, _) => (0..32).find(|n| RISCV[usize::from(*n)] == name),
            _ => None,
        }
    }
}

/// The usual names of `x0` to `x31`.
pub const RISCV: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
    "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
    "t5", "t6",
];

/// Xtensa cores keep the registers of the last functions in a ring of 64, and
/// write them to the stack only when they need the place.
pub(crate) struct Windows {
    /// Where the ring starts for the function that is looked at, in groups of 4.
    base: u32,
    /// Which groups still belong to a function.
    live: u32,
}

impl Windows {
    pub fn new(context: &mut dyn Context) -> Self {
        Self {
            base: context.register(register::WINDOW_BASE).unwrap_or(0),
            live: context.register(register::WINDOW_START).unwrap_or(0),
        }
    }

    /// Goes to the function that called this one with a window `shift` groups
    /// further. Returns its `a0` to `a7`, as far as they are known, when
    /// `sp` is the stack pointer of the called function.
    pub fn caller(&mut self, shift: u32, sp: u32, context: &mut dyn Context) -> Vec<(u16, u32)> {
        self.base = self.base.wrapping_sub(shift) % 16;
        let count = shift.min(2) as u16 * 4;
        if self.live & (1 << self.base) != 0 {
            let number = |n: u16| register::WINDOWS + (self.base as u16 * 4 + n) % 64;
            let values = (0..count).map(|n| Some((n, context.register(number(n))?)));
            return values.collect::<Option<_>>().unwrap_or_default();
        }
        let mut words = |address: u32| {
            let mut bytes = [0; 16];
            let known = context.memory(address, &mut bytes);
            known.then(|| {
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_le_bytes(*b))
                    .collect()
            })
        };
        let Some(mut values) = words(sp.wrapping_sub(16)) else {
            return Vec::new();
        };
        let values: &mut Vec<u32> = &mut values;
        if shift > 1 {
            // The others are below the stack of the function before.
            let before = words(values[1].wrapping_sub(16));
            let before = before.map_or(0, |words: Vec<u32>| words[1]);
            if before != 0 {
                values.extend(words(before.wrapping_sub(32)).unwrap_or_default());
            }
        }
        (0..).zip(values.iter().copied()).collect()
    }
}
