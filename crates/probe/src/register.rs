//! The registers of all supported cores.

/// What a probe is connected to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Architecture {
    /// Arm Cortex-M.
    #[default]
    Arm,
    RiscV,
    Xtensa,
}

/// A core register.
///
/// The numbers of Arm are the selectors that Arm defines for `DCRSR`, which
/// SEGGER's library uses too. Those of the other cores are our own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Register(pub u16);

/// `x0` to `x31`, with the names that programmers use.
const RISCV: u16 = 0x80;
const RISCV_NAMES: [&str; 38] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
    "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
    "t5", "t6", "pc", "mstatus", "mepc", "mcause", "mtval", "mtvec",
];

const XTENSA: u16 = 0x100;
const XTENSA_NAMES: [&str; 24] = [
    "a0",
    "a1",
    "a2",
    "a3",
    "a4",
    "a5",
    "a6",
    "a7",
    "a8",
    "a9",
    "a10",
    "a11",
    "a12",
    "a13",
    "a14",
    "a15",
    "pc",
    "ps",
    "sar",
    "exccause",
    "excvaddr",
    "epc1",
    "windowbase",
    "windowstart",
];
/// The ring with all 64 registers, `ar0` to `ar63`.
const XTENSA_RING: u16 = 0x140;

impl Register {
    pub const SP: Self = Self(13);
    pub const LR: Self = Self(14);
    pub const PC: Self = Self(15);
    pub const XPSR: Self = Self(16);
    pub const MSP: Self = Self(17);
    pub const PSP: Self = Self(18);

    /// Register `s0` to `s31` of the floating point unit of an Arm core.
    pub fn float(number: u16) -> Self {
        Self(0x40 + number)
    }

    /// Register `ar0` to `ar63` of an Xtensa core.
    pub fn ring(number: u16) -> Self {
        Self(XTENSA_RING + number)
    }

    pub fn name(self) -> String {
        let named = |names: &[&str], start: u16| names[usize::from(self.0 - start)].to_owned();
        match self.0 {
            13 => "sp".into(),
            14 => "lr".into(),
            15 => "pc".into(),
            16 => "xpsr".into(),
            17 => "msp".into(),
            18 => "psp".into(),
            0x21 => "fpscr".into(),
            number @ 0x40..=0x5F => format!("s{}", number - 0x40),
            0x80..=0xA5 => named(&RISCV_NAMES, RISCV),
            0x100..=0x117 => named(&XTENSA_NAMES, XTENSA),
            number @ 0x140..=0x17F => format!("ar{}", number - XTENSA_RING),
            number => format!("r{number}"),
        }
    }
}

impl Architecture {
    /// The registers shown to the user, in order. Arm has more if there is a
    /// floating point unit.
    pub fn registers(self) -> Vec<Register> {
        let range = match self {
            Self::Arm => 0..19,
            // The first one is always zero.
            Self::RiscV => RISCV + 1..RISCV + RISCV_NAMES.len() as u16,
            Self::Xtensa => XTENSA..XTENSA + XTENSA_NAMES.len() as u16,
        };
        range.map(Register).collect()
    }

    /// The general register with this number.
    pub fn general(self, number: u16) -> Register {
        Register(match self {
            Self::Arm => number,
            Self::RiscV => RISCV + number,
            Self::Xtensa => XTENSA + number,
        })
    }

    pub fn pc(self) -> Register {
        match self {
            Self::Arm => Register::PC,
            Self::RiscV => Register(RISCV + 32),
            Self::Xtensa => Register(XTENSA + 16),
        }
    }

    pub fn sp(self) -> Register {
        self.general(match self {
            Self::Arm => 13,
            Self::RiscV => 2,
            Self::Xtensa => 1,
        })
    }

    pub fn register(self, name: &str) -> Option<Register> {
        let name = name.to_ascii_lowercase();
        let mut all = self.registers();
        if self == Self::Arm {
            all.push(Register(0x21));
            all.extend((0..32).map(Register::float));
        }
        all.into_iter().find(|register| register.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_cores_have_names() {
        let number = |core: Architecture, name| core.register(name).map(|register| register.0);
        assert_eq!(number(Architecture::Arm, "S3"), Some(0x43));
        assert_eq!(number(Architecture::Arm, "pc"), Some(15));
        assert_eq!(number(Architecture::RiscV, "sp"), Some(0x82));
        assert_eq!(number(Architecture::RiscV, "mcause"), Some(0xA3));
        assert_eq!(number(Architecture::Xtensa, "a15"), Some(0x10F));
        assert_eq!(number(Architecture::Xtensa, "r3"), None);
        for core in [Architecture::Arm, Architecture::RiscV, Architecture::Xtensa] {
            assert_eq!(
                core.sp().name(),
                if core == Architecture::Xtensa {
                    "a1"
                } else {
                    "sp"
                }
            );
            assert_eq!(core.pc().name(), "pc");
        }
    }
}
