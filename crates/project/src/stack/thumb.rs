//! The few Thumb instructions that move the stack or go somewhere else. The
//! names and encodings are those of the Armv7-M and Armv8-M manuals.

/// The number of the stack pointer, the return address and the program counter.
const SP: u16 = 13;
const LR: u16 = 14;
const PC: u16 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Everything that does not matter here.
    Next,
    /// More bytes on the stack, or less if negative.
    Move(i32),
    /// The size is in a register, so it is only known when the program runs.
    MoveBy {
        register: u16,
        add: bool,
    },
    /// The stack pointer is copied to this register.
    Copy(u16),
    /// A register is taken away from `from`.
    Subtract {
        to: u16,
        from: u16,
    },
    /// The stack pointer gets the value of this register.
    Set(u16),
    /// Register and address of a constant that is loaded.
    Load(u16, u32),
    Call(u32),
    /// Through a pointer.
    CallPointer,
    Jump(u32),
    /// Goes to the address in this place.
    JumpTo(u32),
    JumpPointer,
    /// Or goes on.
    Branch(u32),
    /// To one of many places in this function.
    Table,
    Return,
    /// The next instructions, up to this number, only run sometimes.
    Conditional(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub size: u32,
    pub step: Step,
    pub floating: bool,
}

/// Reads the instruction at `address`. `code` starts there.
pub fn decode(address: u32, code: &[u8]) -> Option<Instruction> {
    let half = |at: usize| Some(u16::from_le_bytes([*code.get(at)?, *code.get(at + 1)?]));
    let first = half(0)?;
    let pc = address.wrapping_add(4);
    if first >> 11 < 0b11101 {
        return Some(Instruction {
            size: 2,
            step: narrow(first, pc),
            floating: false,
        });
    }
    let second = half(2)?;
    Some(Instruction {
        size: 4,
        step: wide(first, second, pc),
        floating: first & 0xEC00 == 0xEC00 && matches!(second >> 8 & 15, 10 | 11),
    })
}

/// The lowest `bits` as a number with a sign.
fn signed(value: u32, bits: u32) -> u32 {
    let unused = 32 - bits;
    ((value << unused) as i32 >> unused) as u32
}

fn registers(list: u16) -> i32 {
    list.count_ones() as i32 * 4
}

fn narrow(code: u16, pc: u32) -> Step {
    let low = u32::from(code & 0xFF);
    match code {
        0xB400..=0xB5FF => Step::Move(registers(code & 0x1FF)),
        0xBC00..=0xBCFF => Step::Move(-registers(code & 0xFF)),
        0xBD00..=0xBDFF => Step::Return,
        0xB000..=0xB07F => Step::Move(-i32::from(code & 0x7F) * 4),
        0xB080..=0xB0FF => Step::Move(i32::from(code & 0x7F) * 4),
        0xD000..=0xDDFF => Step::Branch(pc.wrapping_add(signed(low << 1, 9))),
        0xE000..=0xE7FF => Step::Jump(pc.wrapping_add(signed(u32::from(code & 0x7FF) << 1, 12))),
        // CBZ and CBNZ.
        _ if code & 0xF500 == 0xB100 => {
            let offset = (code >> 3 & 0x1F) << 1 | (code >> 9 & 1) << 6;
            Step::Branch(pc.wrapping_add(offset.into()))
        }
        0xBF00..=0xBFFF if code & 15 != 0 => {
            Step::Conditional(4 - (code & 15).trailing_zeros() as u8)
        }
        0x4700..=0x47FF => match (code >> 7 & 1, code >> 3 & 15) {
            (1, _) => Step::CallPointer,
            (_, LR) => Step::Return,
            _ => Step::JumpPointer,
        },
        0x4400..=0x44FF if high_register(code) == SP => Step::MoveBy {
            register: code >> 3 & 15,
            add: true,
        },
        0x4400..=0x44FF if high_register(code) == PC => Step::Table,
        0x4600..=0x46FF if high_register(code) == PC => match code >> 3 & 15 {
            LR => Step::Return,
            _ => Step::Table,
        },
        0x4600..=0x46FF if high_register(code) == SP => Step::Set(code >> 3 & 15),
        0x4600..=0x46FF if code >> 3 & 15 == SP => Step::Copy(high_register(code)),
        0x1A00..=0x1BFF => Step::Subtract {
            to: code & 7,
            from: code >> 3 & 7,
        },
        0x4800..=0x4FFF => Step::Load(code >> 8 & 7, (pc & !3) + low * 4),
        _ => Step::Next,
    }
}

fn high_register(code: u16) -> u16 {
    code >> 4 & 8 | code & 7
}

fn wide(first: u16, second: u16, pc: u32) -> Step {
    if first >> 11 == 0b11110 {
        return if second & 0x8000 != 0 {
            branch(first, second, pc)
        } else {
            constant(first, second)
        };
    }
    let (words, short) = (i32::from(second & 0xFF) * 4, i32::from(second & 0xFF));
    let target = second >> 12;
    match first {
        0xE92D => Step::Move(registers(second)),
        0xE8BD if second & 0x8000 != 0 => Step::Return,
        0xE8BD => Step::Move(-registers(second)),
        0xE96D => Step::Move(words),
        0xE8FD => Step::Move(-words),
        // Registers of the floating point unit.
        0xED2D | 0xED6D => Step::Move(words),
        0xECBD | 0xECFD => Step::Move(-words),
        // One register, with the stack pointer moved before or after.
        0xF84D if second & 0x0F00 == 0x0D00 => Step::Move(short),
        0xF85D if second & 0x0F00 == 0x0B00 && target == PC => Step::Return,
        0xF85D if second & 0x0F00 == 0x0B00 => Step::Move(-short),
        0xE8DF if second & 0xFFE0 == 0xF000 => Step::Table,
        0xF85F | 0xF8DF => {
            let offset = u32::from(second & 0xFFF);
            let base = pc & !3;
            let place = if first == 0xF8DF {
                base.wrapping_add(offset)
            } else {
                base.wrapping_sub(offset)
            };
            match target {
                PC => Step::JumpTo(place),
                register => Step::Load(register, place),
            }
        }
        _ if first & 0xFFF0 == 0xF850 && target == PC && second & 0x0FC0 == 0 => Step::Table,
        _ if matches!(first & 0xFFF0, 0xF850 | 0xF8D0) && target == PC => Step::JumpPointer,
        // SUB and ADD of a register.
        0xEBAD | 0xEB0D if second >> 8 & 15 == SP => Step::MoveBy {
            register: second & 15,
            add: first == 0xEB0D,
        },
        _ if first & 0xFFF0 == 0xEBA0 => Step::Subtract {
            to: second >> 8 & 15,
            from: first & 15,
        },
        _ => Step::Next,
    }
}

fn branch(first: u16, second: u16, pc: u32) -> Step {
    let bit = |value: u16, at: u16| u32::from(value >> at & 1);
    let (sign, j1, j2) = (bit(first, 10), bit(second, 13), bit(second, 11));
    let low = u32::from(second & 0x7FF) << 1;
    if second & 0x1000 == 0 {
        let condition = first >> 6 & 15;
        if second & 0x4000 != 0 || condition >= 14 {
            // Barriers, special registers and the like.
            return Step::Next;
        }
        let high = u32::from(first & 0x3F) << 12;
        let offset = sign << 20 | j2 << 19 | j1 << 18 | high | low;
        return Step::Branch(pc.wrapping_add(signed(offset, 21)));
    }
    let (i1, i2) = (1 ^ j1 ^ sign, 1 ^ j2 ^ sign);
    let high = u32::from(first & 0x3FF) << 12;
    let target = pc.wrapping_add(signed(sign << 24 | i1 << 23 | i2 << 22 | high | low, 25));
    if second & 0x4000 != 0 {
        Step::Call(target)
    } else {
        Step::Jump(target)
    }
}

/// SUB and ADD of a constant.
fn constant(first: u16, second: u16) -> Step {
    if first & 15 != SP || second >> 8 & 15 != SP {
        return Step::Next;
    }
    let value = u32::from(first >> 10 & 1) << 11
        | u32::from(second >> 12 & 7) << 8
        | u32::from(second & 0xFF);
    let sign = match first >> 4 & 0x3F {
        0b01_1010 | 0b01_1011 | 0b10_1010 => 1,
        0b01_0000 | 0b01_0001 | 0b10_0000 => -1,
        _ => return Step::Next,
    };
    let is_plain = first & 0x0200 != 0;
    Step::Move(sign * if is_plain { value } else { expand(value) } as i32)
}

/// `ThumbExpandImm` of the manual.
fn expand(value: u32) -> u32 {
    let byte = value & 0xFF;
    match value >> 8 {
        0 => byte,
        1 => byte << 16 | byte,
        2 => byte << 24 | byte << 8,
        3 => byte << 24 | byte << 16 | byte << 8 | byte,
        _ => (0x80 | value & 0x7F).rotate_right(value >> 7),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(code: &[u16]) -> Step {
        let bytes: Vec<u8> = code.iter().flat_map(|half| half.to_le_bytes()).collect();
        let found = decode(0x1000, &bytes).unwrap();
        assert_eq!(found.size as usize, bytes.len());
        found.step
    }

    #[test]
    fn follows_the_stack_pointer() {
        for (code, bytes) in [
            (&[0xB508][..], 8),        // push {r3, lr}
            (&[0xBC10], -4),           // pop {r4}
            (&[0xB084], 16),           // sub sp, #16
            (&[0xB004], -16),          // add sp, #16
            (&[0xE92D, 0x41F0], 24),   // push.w {r4-r8, lr}
            (&[0xF84D, 0xED04], 4),    // str.w lr, [sp, #-4]!
            (&[0xE96D, 0x4502], 8),    // strd r4, r5, [sp, #-8]!
            (&[0xED2D, 0x8B04], 16),   // vpush {d8-d9}
            (&[0xF5AD, 0x7D00], 512),  // sub.w sp, sp, #512
            (&[0xF6AD, 0x7DFC], 4092), // subw sp, sp, #4092
            (&[0xF50D, 0x7D00], -512), // add.w sp, sp, #512
        ] {
            assert_eq!(step(code), Step::Move(bytes), "{code:04x?}");
        }
        for code in [
            &[0xBD08][..],
            &[0x4770],
            &[0xE8BD, 0x81F0],
            &[0xF85D, 0xFB04],
        ] {
            assert_eq!(step(code), Step::Return, "{code:04x?}");
        }
        let register = Step::MoveBy {
            register: 3,
            add: false,
        };
        assert_eq!(step(&[0xEBAD, 0x0D03]), register);
        assert_eq!(step(&[0x466B]), Step::Copy(3)); // mov r3, sp
        assert_eq!(step(&[0x1A9B]), Step::Subtract { to: 3, from: 3 });
        assert_eq!(step(&[0x469D]), Step::Set(3)); // mov sp, r3
    }

    #[test]
    fn follows_calls_and_branches() {
        assert_eq!(step(&[0xF000, 0xF99B]), Step::Call(0x133A));
        assert_eq!(step(&[0xF7FF, 0xFFDB]), Step::Call(0xFBA));
        assert_eq!(step(&[0xF000, 0xB99B]), Step::Jump(0x133A));
        assert_eq!(step(&[0xE7FE]), Step::Jump(0x1000));
        assert_eq!(step(&[0xD1F6]), Step::Branch(0xFF0));
        assert_eq!(step(&[0xB11B]), Step::Branch(0x100A)); // cbz r3
        assert_eq!(step(&[0x4798]), Step::CallPointer);
        assert_eq!(step(&[0x4718]), Step::JumpPointer);
        assert_eq!(step(&[0xE8DF, 0xF003]), Step::Table);
        assert_eq!(step(&[0xBF08]), Step::Conditional(1));
        assert_eq!(step(&[0xBF01]), Step::Conditional(4));
        assert_eq!(step(&[0xBF00]), Step::Next);
        assert_eq!(step(&[0xF3BF, 0x8F4F]), Step::Next); // dsb sy
        assert_eq!(step(&[0x4B11]), Step::Load(3, 0x1048));
    }
}
