//! What the debugger has to know about the instructions of each core.

use probe::Architecture;

/// Number of bytes of a call, or `None` for other instructions.
pub(crate) fn call_length(core: Architecture, instruction: u32) -> Option<u32> {
    let (first, second) = (instruction & 0xFFFF, instruction >> 16);
    match core {
        Architecture::Arm => {
            if first & 0xF800 == 0xF000 && second & 0xD000 == 0xD000 {
                return Some(4); // BL
            }
            (first & 0xFF80 == 0x4780).then_some(2) // BLX with a register
        }
        Architecture::RiscV => match instruction & 0x7F {
            // JAL and JALR that keep the return address in `ra`.
            0x6F | 0x67 => (instruction >> 7 & 0x1F == 1).then_some(4),
            _ if first & 0xE003 == 0x2001 => Some(2), // C.JAL
            // C.JALR. Without a register it is C.EBREAK.
            _ => (first & 0xF07F == 0x9002 && first & 0xF80 != 0).then_some(2),
        },
        Architecture::Xtensa => {
            // CALL0 to CALL12, and CALLX0 to CALLX12 with a register.
            let call = instruction & 0xF == 5 || instruction & 0xFF_F0CF == 0xC0;
            call.then_some(3)
        }
    }
}

/// Number of bytes of an instruction that waits for an interrupt.
pub(crate) fn sleep_length(core: Architecture, instruction: u32) -> Option<u32> {
    match core {
        // WFI and WFE
        Architecture::Arm => matches!(instruction & 0xFFFF, 0xBF30 | 0xBF20).then_some(2),
        Architecture::RiscV => (instruction == 0x1050_0073).then_some(4),
        // WAITI
        Architecture::Xtensa => (instruction & 0xFF_F0FF == 0x7000).then_some(3),
    }
}

/// The same kind of core for the part that reads programs.
pub(crate) fn of_program(core: symbols::Architecture) -> Architecture {
    match core {
        symbols::Architecture::Arm => Architecture::Arm,
        symbols::Architecture::RiscV => Architecture::RiscV,
        symbols::Architecture::Xtensa => Architecture::Xtensa,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_calls() {
        let arm = |instruction| call_length(Architecture::Arm, instruction);
        assert_eq!(arm(0xFFC6_F7FF), Some(4)); // bl
        assert_eq!(arm(0x0000_4798), Some(2)); // blx r3
        assert_eq!(arm(0x0000_4770), None); // bx lr
        assert_eq!(arm(0xB9F2_F000), None); // b.w
        let riscv = |instruction| call_length(Architecture::RiscV, instruction);
        assert_eq!(riscv(0x00C0_00EF), Some(4)); // jal
        assert_eq!(riscv(0x0000_80E7), Some(4)); // jalr ra
        assert_eq!(riscv(0x1234_9782), Some(2)); // c.jalr a5
        assert_eq!(riscv(0x1234_9002), None); // c.ebreak
        assert_eq!(riscv(0x1234_8082), None); // ret
        assert_eq!(riscv(0x0000_006F), None); // j
        let xtensa = |instruction| call_length(Architecture::Xtensa, instruction);
        assert_eq!(xtensa(0x0000_2065), Some(3)); // call8
        assert_eq!(xtensa(0x0000_08E0), Some(3)); // callx8 a8
        assert_eq!(xtensa(0x0000_0090), None); // retw
    }

    #[test]
    fn recognises_sleep() {
        assert_eq!(sleep_length(Architecture::Arm, 0x1234_BF30), Some(2));
        assert_eq!(sleep_length(Architecture::RiscV, 0x1050_0073), Some(4));
        assert_eq!(sleep_length(Architecture::Xtensa, 0x0800_7000), Some(3));
    }
}
