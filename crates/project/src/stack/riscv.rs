//! The same for RISC-V with 32 bits. Constants are built in two instructions
//! here, and large frames, jumps through a table and far calls use them, so
//! the known content of each register is followed too. The names and encodings
//! are those of the RISC-V manual.

use std::collections::{BTreeMap, HashSet};

use super::{Function, Limit, Memory};

/// The numbers of some registers.
const RA: u8 = 1;
const SP: u8 = 2;
const GP: u8 = 3;
/// Functions that save registers for others return through this one.
const T0: u8 = 5;

/// Every stack starts at a multiple of this.
const ALIGNMENT: i32 = 16;
/// More places than any `switch` has.
const MOST_CASES: u32 = 4096;
/// Longer than the functions of libgcc that save registers.
const MOST_SAVING: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Everything that does not matter here.
    Next,
    /// This register gets a value that is not followed.
    Write(u8),
    Constant(u8, u32),
    Add {
        to: u8,
        from: u8,
        value: i32,
    },
    And {
        to: u8,
        from: u8,
        value: i32,
    },
    AddRegisters {
        to: u8,
        from: [u8; 2],
    },
    SubtractRegisters {
        to: u8,
        from: [u8; 2],
    },
    /// The place in a table: `base` and a multiple of another register.
    Index {
        to: u8,
        base: u8,
    },
    Load {
        to: u8,
        from: u8,
        offset: i32,
    },
    /// More bytes on the stack, or less if negative.
    Move(i32),
    /// Or goes on.
    Branch(u32),
    /// The way back is kept in `link`. It is 0 if there is none.
    Jump {
        link: u8,
        target: u32,
    },
    JumpRegister {
        link: u8,
        register: u8,
        offset: i32,
    },
    Return,
    /// The end of an interrupt or a trap.
    ReturnFromInterrupt,
}

/// What is known about the content of a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Constant(u32),
    /// An address in the stack, with the bytes above it.
    Stack(i32),
    /// Below that by an unknown number of bytes.
    Below(i32),
    /// Somewhere after this constant address.
    Near(u32),
    /// Loaded from a table that starts here.
    Entry(u32),
    /// The same, added to this address.
    Relative(u32, u32),
}

#[derive(Clone)]
struct State {
    registers: [Option<Value>; 32],
    depth: i32,
}

impl State {
    fn get(&self, register: u8) -> Option<Value> {
        match register {
            0 => Some(Value::Constant(0)),
            SP => Some(Value::Stack(self.depth)),
            _ => self.registers[usize::from(register)],
        }
    }

    /// Tells if the stack now ends at an unknown place.
    fn set(&mut self, register: u8, value: Option<Value>) -> bool {
        if register != SP {
            self.registers[usize::from(register)] = value;
            return false;
        }
        match value {
            Some(Value::Stack(depth)) => self.depth = depth.max(0),
            Some(Value::Below(depth)) => self.depth = self.depth.max(depth),
            // Another stack, or an old value that comes back.
            _ => {}
        }
        matches!(value, Some(Value::Below(_)))
    }

    /// A function may change all registers but those that it must save.
    fn forget_after_call(&mut self) {
        for (number, value) in self.registers.iter_mut().enumerate() {
            if !matches!(number, 3 | 4 | 8 | 9 | 18..=27) {
                *value = None;
            }
        }
    }

    /// Follows a step that goes nowhere else. Tells if the stack now ends at
    /// an unknown place.
    fn follow(&mut self, step: Step) -> bool {
        match step {
            Step::Write(to) => self.set(to, None),
            Step::Constant(to, value) => self.set(to, Some(Value::Constant(value))),
            Step::Add { to, from, value } => {
                let value = Some(Value::Constant(value as u32));
                self.set(to, add(self.get(from), value))
            }
            Step::And { to, from, value } => self.set(to, and(self.get(from), value)),
            Step::AddRegisters { to, from: [a, b] } => self.set(to, add(self.get(a), self.get(b))),
            Step::SubtractRegisters { to, from: [a, b] } => {
                self.set(to, subtract(self.get(a), self.get(b)))
            }
            Step::Index { to, base } => self.set(to, add(self.get(base), None)),
            Step::Load { to, from, offset } => {
                let value = match self.get(from) {
                    Some(Value::Near(table)) => {
                        Some(Value::Entry(table.wrapping_add_signed(offset)))
                    }
                    _ => None,
                };
                self.set(to, value)
            }
            Step::Move(bytes) => self.set(SP, Some(Value::Stack(self.depth + bytes))),
            _ => false,
        }
    }
}

fn add(a: Option<Value>, b: Option<Value>) -> Option<Value> {
    use Value::{Below, Constant, Entry, Near, Relative, Stack};
    match (a, b) {
        (Some(Constant(a)), Some(Constant(b))) => Some(Constant(a.wrapping_add(b))),
        (Some(Stack(depth)), Some(Constant(value)))
        | (Some(Constant(value)), Some(Stack(depth))) => {
            Some(Stack(depth.wrapping_sub(value as i32)))
        }
        (Some(Stack(depth) | Below(depth)), _) | (_, Some(Stack(depth) | Below(depth))) => {
            Some(Below(depth))
        }
        (Some(Entry(table)), Some(Constant(base))) | (Some(Constant(base)), Some(Entry(table))) => {
            Some(Relative(table, base))
        }
        (Some(Near(near)), Some(Constant(value))) | (Some(Constant(value)), Some(Near(near))) => {
            Some(Near(near.wrapping_add(value)))
        }
        (Some(Constant(value)), None) | (None, Some(Constant(value))) => Some(Near(value)),
        _ => None,
    }
}

fn subtract(a: Option<Value>, b: Option<Value>) -> Option<Value> {
    use Value::{Below, Constant, Stack};
    match (a, b) {
        (Some(Constant(a)), Some(Constant(b))) => Some(Constant(a.wrapping_sub(b))),
        (Some(Stack(depth)), Some(Constant(value))) => {
            Some(Stack(depth.wrapping_add(value as i32)))
        }
        (Some(Stack(depth) | Below(depth)), _) => Some(Below(depth)),
        _ => None,
    }
}

fn and(value: Option<Value>, mask: i32) -> Option<Value> {
    match value? {
        Value::Constant(value) => Some(Value::Constant(value & mask as u32)),
        // A stricter alignment skips some bytes, here as many as possible.
        Value::Stack(depth) if mask < 0 => Some(Value::Stack(depth + (-mask - ALIGNMENT).max(0))),
        Value::Below(depth) => Some(Value::Below(depth)),
        _ => None,
    }
}

pub struct Walk<'a> {
    pub memory: &'a Memory<'a>,
    pub constants: &'a BTreeMap<u32, bool>,
    pub starts: &'a HashSet<u32>,
    /// Where the register `gp` points to, if the program uses it.
    pub global_pointer: Option<u32>,
    /// The chip has instructions that push and pop many registers.
    pub has_push: bool,
}

impl Walk<'_> {
    fn is_constant(&self, address: u32) -> bool {
        let mark = self.constants.range(..=address).next_back();
        mark.is_some_and(|(_, is_constant)| *is_constant)
    }

    fn decode(&self, address: u32) -> Option<(u32, Step)> {
        decode(address, self.memory.at(address)?, self.has_push)
    }

    /// Goes through all ways of a function and counts the bytes on the stack.
    pub fn follow(&self, start: u32, function: &mut Function) {
        let mut registers = [None; 32];
        registers[usize::from(GP)] = self.global_pointer.map(Value::Constant);
        let mut seen = HashSet::new();
        let mut open = vec![(
            start,
            State {
                registers,
                depth: 0,
            },
        )];
        while let Some((address, state)) = open.pop() {
            self.straight(start, address, state, function, &mut seen, &mut open);
        }
    }

    /// Up to the next jump or return.
    fn straight(
        &self,
        start: u32,
        mut address: u32,
        mut state: State,
        function: &mut Function,
        seen: &mut HashSet<u32>,
        open: &mut Vec<(u32, State)>,
    ) {
        let end = function.end;
        let is_inside = |target: u32| {
            (start..end).contains(&target) && (target == start || !self.starts.contains(&target))
        };
        while (start..end).contains(&address) && !self.is_constant(address) && seen.insert(address)
        {
            let Some((size, step)) = self.decode(address) else {
                return;
            };
            let mut go = |target: u32, state: &State, function: &mut Function| {
                if is_inside(target) {
                    open.push((target, state.clone()));
                } else {
                    function.calls.push((state.depth as u32, target));
                }
            };
            match step {
                Step::Return => return,
                Step::ReturnFromInterrupt => {
                    function.interrupt = true;
                    return;
                }
                Step::Branch(target) => go(target, &state, function),
                Step::Jump { link: 0, target } => return go(target, &state, function),
                Step::Jump { link, target } => self.call(link, target, &mut state, function),
                Step::JumpRegister {
                    link,
                    register,
                    offset,
                } => match (state.get(register), link) {
                    (Some(Value::Constant(base)), 0) => {
                        return go(base.wrapping_add_signed(offset) & !1, &state, function);
                    }
                    (Some(Value::Constant(base)), _) => {
                        let target = base.wrapping_add_signed(offset) & !1;
                        self.call(link, target, &mut state, function);
                    }
                    (value, 0) => {
                        let cases = self.cases(value, is_inside);
                        let is_return = value.is_none() && matches!(register, RA | T0);
                        if cases.is_empty() && !is_return {
                            function.limits.insert(Limit::Pointer);
                        }
                        for target in cases {
                            go(target, &state, function);
                        }
                        return;
                    }
                    _ => {
                        function.limits.insert(Limit::Pointer);
                        state.forget_after_call();
                    }
                },
                step => {
                    if state.follow(step) {
                        function.limits.insert(Limit::Dynamic);
                    }
                }
            }
            function.own = function.own.max(state.depth as u32);
            address += size;
        }
    }

    fn call(&self, link: u8, target: u32, state: &mut State, function: &mut Function) {
        if link == T0 && self.save(target, state) {
            function.savers.insert(target);
            return;
        }
        function.calls.push((state.depth as u32, target));
        state.forget_after_call();
    }

    /// With `-msave-restore`, functions of libgcc save the registers and leave
    /// them on the stack of the function that has called them.
    fn save(&self, mut address: u32, state: &mut State) -> bool {
        let mut inner = state.clone();
        for _ in 0..MOST_SAVING {
            let Some((size, step)) = self.decode(address) else {
                return false;
            };
            address += size;
            match step {
                Step::JumpRegister {
                    link: 0,
                    register: T0,
                    ..
                } => {
                    state.depth = inner.depth;
                    return true;
                }
                Step::Jump { link: 0, target } => address = target,
                Step::Branch(_) | Step::Jump { .. } | Step::JumpRegister { .. } => return false,
                Step::Return | Step::ReturnFromInterrupt => return false,
                step => {
                    inner.follow(step);
                }
            }
        }
        false
    }

    /// The places in the function that a table leads to. A table of other
    /// functions has none.
    fn cases(&self, value: Option<Value>, is_inside: impl Fn(u32) -> bool) -> Vec<u32> {
        let (table, base) = match value {
            Some(Value::Entry(table)) => (table, 0),
            Some(Value::Relative(table, base)) => (table, base),
            _ => return Vec::new(),
        };
        (0..MOST_CASES)
            .map_while(|index| self.memory.word(table.wrapping_add(index * 4)))
            .map(|word| word.wrapping_add(base))
            .take_while(|target| is_inside(*target))
            .collect()
    }
}

/// Some bits of the instruction, moved to `at`.
fn bits(code: u32, from: u32, count: u32, at: u32) -> u32 {
    (code >> from & ((1 << count) - 1)) << at
}

/// The lowest `count` bits as a number with a sign.
fn signed(value: u32, count: u32) -> i32 {
    let unused = 32 - count;
    (value << unused) as i32 >> unused
}

/// Size and meaning of the instruction at `address`. `code` starts there.
fn decode(address: u32, code: &[u8], has_push: bool) -> Option<(u32, Step)> {
    let low = u16::from_le_bytes(code.get(..2)?.try_into().ok()?);
    if low & 3 != 3 {
        return Some((2, narrow(low.into(), address, has_push)));
    }
    let code = u32::from_le_bytes(code.get(..4)?.try_into().ok()?);
    Some((4, wide(code, address)))
}

fn wide(code: u32, address: u32) -> Step {
    let register = |from: u32| bits(code, from, 5, 0) as u8;
    let (to, first, second) = (register(7), register(15), register(20));
    let kind = bits(code, 12, 3, 0);
    let value = code as i32 >> 20;
    match code & 0x7F {
        0x37 => Step::Constant(to, code & 0xFFFF_F000),
        0x17 => Step::Constant(to, address.wrapping_add(code & 0xFFFF_F000)),
        0x6F => {
            let offset = bits(code, 31, 1, 20)
                | bits(code, 21, 10, 1)
                | bits(code, 20, 1, 11)
                | bits(code, 12, 8, 12);
            Step::Jump {
                link: to,
                target: address.wrapping_add_signed(signed(offset, 21)),
            }
        }
        0x67 => Step::JumpRegister {
            link: to,
            register: first,
            offset: value,
        },
        0x63 => {
            let offset = bits(code, 31, 1, 12)
                | bits(code, 25, 6, 5)
                | bits(code, 8, 4, 1)
                | bits(code, 7, 1, 11);
            Step::Branch(address.wrapping_add_signed(signed(offset, 13)))
        }
        0x03 if kind == 2 => Step::Load {
            to,
            from: first,
            offset: value,
        },
        0x13 if kind == 0 => Step::Add {
            to,
            from: first,
            value,
        },
        0x13 if kind == 7 => Step::And {
            to,
            from: first,
            value,
        },
        0x33 => match (code >> 25, kind) {
            (0, 0) => Step::AddRegisters {
                to,
                from: [first, second],
            },
            (0x20, 0) => Step::SubtractRegisters {
                to,
                from: [first, second],
            },
            // SH1ADD, SH2ADD and SH3ADD.
            (0x10, 2 | 4 | 6) => Step::Index { to, base: second },
            _ => Step::Write(to),
        },
        0x73 if code == 0x3020_0073 => Step::ReturnFromInterrupt,
        // Stores, barriers and most of the floating point unit.
        0x23 | 0x27 | 0x07 | 0x0F | 0x43 | 0x47 | 0x4B | 0x4F => Step::Next,
        // Of these, only comparisons, conversions and moves write a register.
        0x53 if !matches!(code >> 27, 0x14 | 0x18 | 0x1C) => Step::Next,
        _ => Step::Write(to),
    }
}

/// Instructions with 16 bits.
fn narrow(code: u32, address: u32, has_push: bool) -> Step {
    let full = bits(code, 7, 5, 0) as u8;
    let other = bits(code, 2, 5, 0) as u8;
    // Registers with three bits are x8 to x15.
    let (high, low) = (bits(code, 7, 3, 0) as u8 + 8, bits(code, 2, 3, 0) as u8 + 8);
    let value = signed(bits(code, 12, 1, 5) | bits(code, 2, 5, 0), 6);
    match (code & 3, code >> 13) {
        (0, 0) => {
            let offset = bits(code, 11, 2, 4)
                | bits(code, 7, 4, 6)
                | bits(code, 6, 1, 2)
                | bits(code, 5, 1, 3);
            Step::Add {
                to: low,
                from: SP,
                value: offset as i32,
            }
        }
        (0, 2) => Step::Load {
            to: low,
            from: high,
            offset: (bits(code, 10, 3, 3) | bits(code, 6, 1, 2) | bits(code, 5, 1, 6)) as i32,
        },
        // Loads of one or two bytes.
        (0, 4) if bits(code, 10, 3, 0) < 2 => Step::Write(low),
        (1, 0) => Step::Add {
            to: full,
            from: full,
            value,
        },
        (1, 1 | 5) => {
            let offset = bits(code, 12, 1, 11)
                | bits(code, 11, 1, 4)
                | bits(code, 9, 2, 8)
                | bits(code, 8, 1, 10)
                | bits(code, 7, 1, 6)
                | bits(code, 6, 1, 7)
                | bits(code, 3, 3, 1)
                | bits(code, 2, 1, 5);
            Step::Jump {
                link: if code >> 13 == 1 { RA } else { 0 },
                target: address.wrapping_add_signed(signed(offset, 12)),
            }
        }
        (1, 2) => Step::Constant(full, value as u32),
        (1, 3) if full == SP => {
            let offset = bits(code, 12, 1, 9)
                | bits(code, 6, 1, 4)
                | bits(code, 5, 1, 6)
                | bits(code, 3, 2, 7)
                | bits(code, 2, 1, 5);
            Step::Move(-signed(offset, 10))
        }
        (1, 3) => Step::Constant(full, (value << 12) as u32),
        (1, 4) => Step::Write(high),
        (1, _) => {
            let offset = bits(code, 12, 1, 8)
                | bits(code, 10, 2, 3)
                | bits(code, 5, 2, 6)
                | bits(code, 3, 2, 1)
                | bits(code, 2, 1, 5);
            Step::Branch(address.wrapping_add_signed(signed(offset, 9)))
        }
        (2, 0 | 2) => Step::Write(full),
        (2, 4) => match (bits(code, 12, 1, 0), full, other) {
            // Stops for the debugger.
            (1, 0, 0) => Step::Next,
            (link, _, 0) => Step::JumpRegister {
                link: link as u8,
                register: full,
                offset: 0,
            },
            (0, ..) => Step::Add {
                to: full,
                from: other,
                value: 0,
            },
            _ => Step::AddRegisters {
                to: full,
                from: [full, other],
            },
        },
        (2, 5) if has_push => push(code),
        _ => Step::Next,
    }
}

/// CM.PUSH, CM.POP and CM.POPRET.
fn push(code: u32) -> Step {
    let registers = match bits(code, 4, 4, 0) {
        0..=7 => 16,
        8..=11 => 32,
        12..=14 => 48,
        _ => 64,
    };
    let bytes = registers + bits(code, 2, 2, 4) as i32;
    match bits(code, 8, 5, 0) {
        0x18 => Step::Move(bytes),
        0x1A => Step::Move(-bytes),
        0x1C | 0x1E => Step::Return,
        _ => Step::Next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(code: u32) -> Step {
        let size = if code & 3 == 3 { 4 } else { 2 };
        let found = decode(0x1000, &code.to_le_bytes(), true).unwrap();
        assert_eq!(found.0, size);
        found.1
    }

    #[test]
    fn a_wrong_alignment_never_makes_the_stack_smaller() {
        let stack = Some(Value::Stack(32));
        assert_eq!(and(stack, -64), Some(Value::Stack(80)));
        assert_eq!(and(stack, -16), stack);
        assert_eq!(and(stack, 15), None);
    }

    #[test]
    fn reads_instructions() {
        let sp = |value| Step::Add {
            to: SP,
            from: SP,
            value,
        };
        assert_eq!(step(0x1141), sp(-16)); // addi sp, sp, -16
        assert_eq!(step(0xFE01_0113), sp(-32)); // the same with 32 bits
        assert_eq!(step(0x7139), Step::Move(64)); // addi sp, sp, -64
        assert_eq!(step(0x6121), Step::Move(-64)); // addi sp, sp, 64
        assert_eq!(step(0xB842), Step::Move(16)); // cm.push {ra}, -16
        assert_eq!(step(0x3020_0073), Step::ReturnFromInterrupt);
        assert_eq!(step(0x7_72B7), Step::Constant(5, 0x7_7000)); // lui t0, 0x77
        let ret = Step::JumpRegister {
            link: 0,
            register: RA,
            offset: 0,
        };
        assert_eq!(step(0x8082), ret);
        assert_eq!(step(0x0000_8067), ret);
        assert_eq!(
            step(0x0000_006F),
            Step::Jump {
                link: 0,
                target: 0x1000
            }
        );
        assert_eq!(
            step(0xA001),
            Step::Jump {
                link: 0,
                target: 0x1000
            }
        );
    }
}
