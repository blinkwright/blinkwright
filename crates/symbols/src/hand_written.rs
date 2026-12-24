//! What a function without a description by the compiler has put on the stack.
//!
//! `strcpy` and others of the C library are written in assembly. This follows
//! their instructions from the start to where the program stands, and counts.

use std::collections::HashMap;

/// Longer ones are not followed.
const LIMIT: usize = 2000;
const LINK: u16 = 14;
const PC: u16 = 15;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stack {
    /// Bytes between the stack pointer and its value before the call.
    pub depth: u32,
    /// Registers of the caller, with their distance below that value.
    pub saved: Vec<(u16, u32)>,
}

impl Stack {
    fn push(&mut self, registers: impl DoubleEndedIterator<Item = u16>) {
        for register in registers.rev() {
            self.depth += 4;
            // A second copy is no longer from the caller.
            if !self.saved.iter().any(|(known, _)| *known == register) {
                self.saved.push((register, self.depth));
            }
        }
    }

    fn pop(&mut self, bytes: u32) {
        self.depth = self.depth.saturating_sub(bytes);
        self.saved.retain(|(_, place)| *place <= self.depth);
    }
}

/// Where the program can go after an instruction.
struct Next {
    size: u32,
    /// The instruction after it can be the next one.
    continues: bool,
    jump: Option<u32>,
}

/// The stack at `end`, in the function that begins at `start`. None if the
/// instructions do not tell.
pub fn stack_at(start: u32, end: u32, mut code: impl FnMut(u32) -> Option<u16>) -> Option<Stack> {
    let mut seen = HashMap::new();
    // Address, stack, and how many of the next instructions have a condition.
    let mut open = vec![(start, Stack::default(), 0)];
    while let Some((address, mut stack, conditions)) = open.pop() {
        if address == end {
            return Some(stack);
        }
        if seen.len() > LIMIT || seen.insert(address, ()).is_some() {
            continue;
        }
        let first = code(address)?;
        let second = if first >> 11 > 0b11100 {
            Some(code(address + 2)?)
        } else {
            None
        };
        let next = match second {
            None => short(address, first, &mut stack),
            Some(second) => long(address, first, second, &mut stack),
        }?;
        let begins = first & 0xFF00 == 0xBF00 && first & 0xF != 0;
        let conditions_after = if begins {
            4 - (first & 0xF).trailing_zeros()
        } else {
            u32::saturating_sub(conditions, 1)
        };
        if let Some(target) = next.jump {
            open.push((target, stack.clone(), 0));
        }
        if next.continues || conditions > 0 {
            open.push((address + next.size, stack, conditions_after));
        }
    }
    None
}

fn listed(registers: u16) -> impl DoubleEndedIterator<Item = u16> {
    (0..16).filter(move |number| registers & 1 << number != 0)
}

/// A number with `bits` bits and a sign, added to where the core counts from.
fn target(address: u32, value: u32, bits: u32) -> u32 {
    let shift = 32 - bits;
    let distance = (value << shift) as i32 >> shift;
    address.wrapping_add(4).wrapping_add(distance as u32)
}

/// An instruction with 16 bits.
fn short(address: u32, code: u16, stack: &mut Stack) -> Option<Next> {
    let mut next = Next {
        size: 2,
        continues: true,
        jump: None,
    };
    let word = u32::from(code);
    let link = |register: u16| if code & 0x100 != 0 { 1 << register } else { 0 };
    match code {
        // push, pop
        0xB400..=0xB5FF => stack.push(listed(code & 0xFF | link(LINK))),
        0xBC00..=0xBDFF => {
            let registers = code & 0xFF | link(PC);
            next.continues = registers & 1 << PC == 0;
            // The next instructions may run without it, if it has a condition.
            if next.continues {
                stack.pop(registers.count_ones() * 4);
            }
        }
        // add sp, sub sp
        0xB000..=0xB07F => stack.pop((word & 0x7F) * 4),
        0xB080..=0xB0FF => stack.depth += (word & 0x7F) * 4,
        // bx
        0x4700..=0x477F => next.continues = false,
        // add, mov to sp
        _ if code & 0xFF87 == 0x4485 || code & 0xFF87 == 0x4685 => return None,
        // cbz, cbnz
        _ if code & 0xF500 == 0xB100 => {
            let distance = (word >> 9 & 1) << 6 | (word >> 3 & 0x1F) << 1;
            next.jump = Some(address + 4 + distance);
        }
        // b with a condition, b
        0xD000..=0xDDFF => next.jump = Some(target(address, (word & 0xFF) << 1, 9)),
        0xE000..=0xE7FF => {
            next.jump = Some(target(address, (word & 0x7FF) << 1, 12));
            next.continues = false;
        }
        _ => {}
    }
    Some(next)
}

/// An instruction with 32 bits.
fn long(address: u32, first: u16, second: u16, stack: &mut Stack) -> Option<Next> {
    let mut next = Next {
        size: 4,
        continues: true,
        jump: None,
    };
    let (high, low) = (u32::from(first), u32::from(second));
    let byte = low & 0xFF;
    let register = second >> 12;
    match first {
        // push.w, pop.w
        0xE92D => stack.push(listed(second)),
        0xE8BD => {
            next.continues = second & 1 << PC == 0;
            if next.continues {
                stack.pop(second.count_ones() * 4);
            }
        }
        // str rt, [sp, #-n]! and ldr rt, [sp], #n
        0xF84D if second & 0xF00 == 0xD00 => {
            stack.depth += byte.checked_sub(4)?;
            stack.push([register].into_iter());
        }
        0xF85D if second & 0xF00 == 0xB00 => {
            next.continues = register != PC;
            if next.continues {
                stack.pop(byte);
            }
        }
        // strd rt, rt2, [sp, #-n]! and ldrd rt, rt2, [sp], #n
        0xE96D => {
            stack.depth += (byte * 4).checked_sub(8)?;
            stack.push([register, second >> 8 & 0xF].into_iter());
        }
        0xE8FD => stack.pop(byte * 4),
        // vpush, vpop
        _ if first & 0xFFBF == 0xED2D => stack.depth += byte * 4,
        _ if first & 0xFFBF == 0xECBD => stack.pop(byte * 4),
        // add and sub of a small number to sp, or anything else into it
        0xF10D | 0xF20D if second & 0xFF00 == 0x0D00 => stack.pop(byte),
        0xF1AD | 0xF2AD if second & 0xFF00 == 0x0D00 => stack.depth += byte,
        0xF10D | 0xF20D | 0xF1AD | 0xF2AD if second & 0x0F00 == 0x0D00 => return None,
        // tbb, tbh
        0xE8D0..=0xE8DF if second & 0xFFE0 == 0xF000 => return None,
        // b.w with a condition
        0xF000..=0xF7FF if second & 0xD000 == 0x8000 && high >> 6 & 0xF < 0xE => {
            let sign = high >> 10 & 1;
            let (one, two) = (low >> 13 & 1, low >> 11 & 1);
            let value =
                sign << 20 | two << 19 | one << 18 | (high & 0x3F) << 12 | (low & 0x7FF) << 1;
            next.jump = Some(target(address, value, 21));
        }
        // b.w
        0xF000..=0xF7FF if second & 0xD000 == 0x9000 => {
            let sign = high >> 10 & 1;
            let bit = |place: u32| (low >> place & 1 ^ sign) ^ 1;
            let value = sign << 24
                | bit(13) << 23
                | bit(11) << 22
                | (high & 0x3FF) << 12
                | (low & 0x7FF) << 1;
            next.jump = Some(target(address, value, 25));
            next.continues = false;
        }
        _ => {}
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::{Stack, stack_at};

    /// Halfwords from address 0, and the stack before the one with this index.
    fn at(code: &[u16], index: u32) -> Option<Stack> {
        stack_at(0, index * 2, |address| {
            code.get(address as usize / 2).copied()
        })
    }

    fn depth(code: &[u16], index: u32) -> Option<u32> {
        at(code, index).map(|stack| stack.depth)
    }

    #[test]
    fn finds_saved_registers() {
        // push {r4, r5, lr}; sub sp, #8; nop
        let stack = at(&[0xB530, 0xB082, 0xBF00], 2).unwrap();
        assert_eq!(stack.depth, 20);
        assert_eq!(stack.saved, [(14, 4), (5, 8), (4, 12)]);
        // str.w r4, [sp, #-4]!; strd r5, r6, [sp, #-16]!
        let stack = at(&[0xF84D, 0x4D04, 0xE96D, 0x5604, 0xBF00], 4).unwrap();
        assert_eq!(stack.depth, 20);
        assert_eq!(stack.saved, [(4, 4), (6, 16), (5, 20)]);
    }

    #[test]
    fn follows_each_way() {
        // As in `strcpy`: beq over the push and the return, then without it.
        let code = [
            0xD004, // beq 6
            0xF84D, 0x4D04, // push {r4}
            0xF85D, 0x4B04, // pop {r4}
            0x4770, // bx lr
            0xBF00,
        ];
        assert_eq!(depth(&code, 3), Some(4));
        assert_eq!(depth(&code, 5), Some(0));
        assert_eq!(depth(&code, 6), Some(0));
        // push {r4}; it eq; bxeq lr; nop
        assert_eq!(depth(&[0xB410, 0xBF08, 0x4770, 0xBF00], 3), Some(4));
        // cbz r0, 4; push {r4}; pop {r4}; b 4; nop
        let code = [0xB110, 0xB410, 0xBC10, 0xE7FF, 0xBF00];
        assert_eq!(depth(&code, 2), Some(4));
        assert_eq!(depth(&code, 4), Some(0));
        // b.w to 4, over a push
        assert_eq!(depth(&[0xF000, 0xB801, 0xB410, 0xBF00], 3), Some(0));
        // A loop ends, and what nobody reaches is not guessed.
        assert_eq!(depth(&[0xE7FE, 0xBF00], 1), None);
        // mov sp, r7
        assert_eq!(depth(&[0x46BD, 0xBF00], 1), None);
    }
}
