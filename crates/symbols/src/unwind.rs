//! Finds the chain of calling functions.

use std::collections::HashMap;

use gimli::{BaseAddresses, CfaRule, DebugFrame, LittleEndian, RegisterRule, UnwindSection as _};

use crate::{Architecture, Context, Location, Program, arch::Windows, hand_written, register};

/// A damaged stack must not give an endless list.
const LIMIT: usize = 64;
const UNKNOWN: &str = "unknown";

/// A function that waits for the one before it in the list.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub function: String,
    pub location: Option<Location>,
    pub address: u32,
    /// The registers as this function sees them, as far as they are known.
    pub(crate) registers: HashMap<u16, u32>,
    /// The stack pointer before the call.
    pub(crate) cfa: Option<u32>,
    /// Its number.
    pub(crate) sp: u16,
    /// Only the first function owns the real registers.
    pub(crate) top: bool,
    /// The inlined copy inside the function, if it is one.
    pub(crate) inlined: Option<usize>,
    /// An address inside the last instruction that ran.
    pub(crate) lookup: u32,
}

impl Frame {
    /// False for the functions that wait for another one. Inlined copies count
    /// as the function that contains them.
    pub fn is_innermost(&self) -> bool {
        self.top
    }

    /// The registers of this function, as far as they are known.
    pub fn register(&self, number: u16) -> Option<u32> {
        self.registers.get(&number).copied()
    }

    /// The stack pointer before this function was called.
    pub fn stack_before(&self) -> Option<u32> {
        self.cfa
    }

    /// Whether an exception stopped the function here, and others run now.
    pub fn was_interrupted(&self) -> bool {
        !self.top && self.lookup == self.address
    }

    pub fn stack_pointer(&self) -> Option<u32> {
        self.registers.get(&self.sp).copied()
    }
}

/// The registers of the core belong to another thread.
struct OnlyMemory<'a>(&'a mut dyn Context);

impl Context for OnlyMemory<'_> {
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        self.0.memory(address, data)
    }

    fn register(&mut self, _: u16) -> Option<u32> {
        None
    }
}

struct Step {
    registers: HashMap<u16, u32>,
    cfa: Option<u32>,
    /// The address is the next instruction, not the one after a call.
    exact: bool,
}

impl Program {
    /// The functions that are active now, innermost first.
    pub fn unwind(&self, context: &mut dyn Context) -> Vec<Frame> {
        self.unwind_to(LIMIT, context)
    }

    /// Only the first of them, which is faster.
    pub fn innermost(&self, context: &mut dyn Context) -> Option<Frame> {
        self.unwind_to(1, context).into_iter().next()
    }

    fn unwind_to(&self, limit: usize, context: &mut dyn Context) -> Vec<Frame> {
        let registers = (0..self.architecture.general()).chain([self.architecture.pc()]);
        let registers = registers
            .filter_map(|number| Some((number, context.register(number)?)))
            .collect();
        self.unwind_from(registers, true, limit, context)
    }

    /// The functions of a thread that waits, from its saved registers. `exact`
    /// means that it continues at this address, and not after a call.
    pub fn unwind_saved(
        &self,
        registers: &HashMap<u16, u32>,
        exact: bool,
        context: &mut dyn Context,
    ) -> Vec<Frame> {
        let context = &mut OnlyMemory(context);
        let mut frames = self.unwind_from(registers.clone(), exact, LIMIT, context);
        // Below the first function of a thread there is only a pattern.
        while frames.len() > 1 && frames.last().is_some_and(|f| f.function == UNKNOWN) {
            frames.pop();
        }
        for frame in &mut frames {
            frame.top = false;
        }
        frames
    }

    fn unwind_from(
        &self,
        registers: HashMap<u16, u32>,
        exact: bool,
        limit: usize,
        context: &mut dyn Context,
    ) -> Vec<Frame> {
        let core = self.architecture;
        let mut windows = (core == Architecture::Xtensa).then(|| Windows::new(context));
        let mut step = Step {
            registers,
            cfa: None,
            exact,
        };
        let mut frames = Vec::new();
        while frames.len() < limit {
            let Some(&pc) = step.registers.get(&core.pc()) else {
                break;
            };
            let pc = core.code(pc);
            // After a call, the return address can belong to the next line.
            let lookup = if step.exact { pc } else { pc.saturating_sub(1) };
            let next = match &mut windows {
                Some(windows) => self.window_caller(&mut step, lookup, windows, context),
                None => self.caller(&mut step, lookup, frames.is_empty(), context),
            };
            self.add_frames(&mut frames, &step, pc, lookup);
            match next {
                Some(next) if self.is_made_up(&next, context) => break,
                Some(next)
                    if next.registers.get(&core.sp()) != step.registers.get(&core.sp())
                        || next.registers.get(&core.pc()) != step.registers.get(&core.pc()) =>
                {
                    step = next;
                }
                _ => break,
            }
        }
        frames
    }

    /// Systems start a thread as if another function had called it. Its return
    /// address is the begin of that function, which no call can leave behind,
    /// except one at the very end of the function before.
    fn is_made_up(&self, step: &Step, context: &mut dyn Context) -> bool {
        if self.architecture != Architecture::Arm || step.exact {
            return false;
        }
        let pc = step.registers.get(&self.architecture.pc());
        let Some(pc) = pc.map(|pc| self.architecture.code(*pc)) else {
            return false;
        };
        let starts = |(_, start): (&String, &u32)| self.architecture.code(*start) == pc;
        let mut code = [0; 4];
        if !self.labels().any(starts) || !context.memory(pc.wrapping_sub(4), &mut code) {
            return false;
        }
        let first = u16::from_le_bytes([code[0], code[1]]);
        let second = u16::from_le_bytes([code[2], code[3]]);
        let direct = first & 0xF800 == 0xF000 && second & 0xC000 == 0xC000;
        let by_register = second & 0xFF87 == 0x4780;
        !direct && !by_register
    }

    /// One frame for the function, and one more for each inlined copy.
    fn add_frames(&self, frames: &mut Vec<Frame>, step: &Step, pc: u32, lookup: u32) {
        let top = frames.is_empty();
        let mut location = self.location(lookup);
        let mut add = |function: String, location: Option<Location>, inlined| {
            frames.push(Frame {
                function,
                location,
                address: pc,
                registers: step.registers.clone(),
                cfa: step.cfa,
                sp: self.architecture.sp(),
                top,
                inlined,
                lookup,
            });
        };
        let Some(function) = self.function_at(lookup) else {
            let name = self.symbol_before(lookup);
            return add(name.unwrap_or_else(|| UNKNOWN.into()), location, None);
        };
        for (index, inlined) in function.inlined.iter().enumerate().rev() {
            if inlined.ranges.iter().any(|r| r.contains(&lookup)) {
                add(inlined.name.clone(), location, Some(index));
                location = inlined.call.clone();
            }
        }
        add(function.name.clone(), location, None);
    }

    /// Assembly functions have only a name in the symbol table.
    fn symbol_before(&self, address: u32) -> Option<String> {
        self.label_before(address).map(|(name, _)| name.clone())
    }

    fn label_before(&self, address: u32) -> Option<(&String, u32)> {
        self.labels()
            .filter(|(name, _)| !self.names_no_code.contains(*name))
            .filter(|(_, start)| address >= **start && address - **start < 0x1000)
            .max_by_key(|(_, start)| **start)
            .map(|(name, start)| (name, *start))
    }

    fn caller(
        &self,
        step: &mut Step,
        lookup: u32,
        top: bool,
        context: &mut dyn Context,
    ) -> Option<Step> {
        let mut registers = self
            .saved_registers(step, lookup, context)
            .or_else(|| self.undescribed_caller(step, top, context))?;
        let mut return_address = *registers.get(&self.architecture.link())?;
        let mut exact = false;
        if self.architecture == Architecture::Arm && return_address >> 24 == 0xFF {
            if return_address == u32::MAX {
                return None;
            }
            return_address = interrupted(return_address, &mut registers, context)?;
            exact = true;
        }
        if return_address & !1 == 0 {
            return None;
        }
        registers.insert(self.architecture.pc(), return_address & !1);
        Some(Step {
            registers,
            cfa: None,
            exact,
        })
    }

    /// Without a description, only a function that was not left through a call
    /// can still have its return address in the register. The handler of a
    /// crash is often written in assembly too, and calls others. What it has
    /// put on the stack is trusted only if it leads back from an exception.
    fn undescribed_caller(
        &self,
        step: &mut Step,
        top: bool,
        context: &mut dyn Context,
    ) -> Option<HashMap<u16, u32>> {
        let registers = self.registers_before(step, context);
        let link = registers.get(&self.architecture.link());
        let from_exception = self.architecture == Architecture::Arm
            && link.is_some_and(|link| link >> 24 == 0xFF && *link != u32::MAX);
        if top || step.exact || from_exception {
            return Some(registers);
        }
        step.cfa = None;
        None
    }

    /// The registers of the caller of a function without a description, as far
    /// as its instructions tell.
    fn registers_before(&self, step: &mut Step, context: &mut dyn Context) -> HashMap<u16, u32> {
        let core = self.architecture;
        let address = core.code(step.registers.get(&core.pc()).copied().unwrap_or(0));
        let mut registers = step.registers.clone();
        // The caller has its own values, but not in these registers.
        registers.retain(|number, _| !core.is_scratch(*number));
        if core != Architecture::Arm {
            return registers;
        }
        let word = |address: u32, context: &mut dyn Context| {
            let mut bytes = [0; 4];
            let read = context.memory(address, &mut bytes);
            read.then(|| u32::from_le_bytes(bytes))
        };
        let stack = self.label_before(address).and_then(|(_, start)| {
            hand_written::stack_at(core.code(start), address, |address| {
                let mut bytes = [0; 2];
                let read = context.memory(address, &mut bytes);
                read.then(|| u16::from_le_bytes(bytes))
            })
        });
        let (Some(stack), Some(&sp)) = (stack, registers.get(&core.sp())) else {
            return registers;
        };
        let before = sp.wrapping_add(stack.depth);
        for (number, place) in stack.saved {
            if core.is_scratch(number) {
                continue;
            }
            match word(before.wrapping_sub(place), context) {
                Some(value) => registers.insert(number, value),
                None => registers.remove(&number),
            };
        }
        registers.insert(core.sp(), before);
        step.cfa = Some(before);
        registers
    }

    /// The caller on an Xtensa core. The return address says how far the
    /// registers have moved, so the compiler only has to tell where the stack
    /// of the function starts.
    fn window_caller(
        &self,
        step: &mut Step,
        lookup: u32,
        windows: &mut Windows,
        context: &mut dyn Context,
    ) -> Option<Step> {
        let core = Architecture::Xtensa;
        let sp = *step.registers.get(&core.sp())?;
        self.saved_registers(step, lookup, context);
        let pc = *step.registers.get(&core.pc())?;
        // All code is in the same quarter of the memory.
        let target = |link: u32| link & 0x3FFF_FFFF | pc & 0xC000_0000;
        if step.exact
            && self
                .function_range(pc)
                .is_some_and(|range| range.start == pc)
        {
            // The first instruction moves the registers. Until then, the
            // return address is where the caller has put it.
            let mut registers = step.registers.clone();
            let link = *registers.get(&8)?;
            registers.insert(core.pc(), target(link));
            return (link >> 30 == 2).then_some(Step {
                registers,
                cfa: None,
                exact: false,
            });
        }
        let link = *step.registers.get(&core.link())?;
        let shift = link >> 30;
        if link == 0 || shift == 0 {
            return None;
        }
        let mut registers: HashMap<u16, u32> =
            windows.caller(shift, sp, context).into_iter().collect();
        registers.insert(core.pc(), target(link));
        // Stacks grow down. Anything else is left from a program before.
        let grows = registers.get(&core.sp()).is_some_and(|caller| *caller > sp);
        grows.then_some(Step {
            registers,
            cfa: None,
            exact: false,
        })
    }

    /// The registers of the caller, from the description by the compiler.
    fn saved_registers(
        &self,
        step: &mut Step,
        lookup: u32,
        context: &mut dyn Context,
    ) -> Option<HashMap<u16, u32>> {
        let mut section = DebugFrame::new(&self.frames, LittleEndian);
        section.set_address_size(4);
        let bases = BaseAddresses::default();
        let entry = section
            .fde_for_address(&bases, lookup.into(), DebugFrame::cie_from_offset)
            .ok()?;
        // The linker leaves descriptions of functions that it removed at 0.
        // They must not describe the ROM of a chip.
        let holds_zero = |(start, content): &(u32, Vec<u8>)| *start == 0 && !content.is_empty();
        let has_code = !self.sections.is_empty();
        if entry.initial_address() == 0 && has_code && !self.sections.iter().any(holds_zero) {
            return None;
        }
        let mut unwind = gimli::UnwindContext::new();
        let row = entry
            .unwind_info_for_address(&section, &bases, &mut unwind, lookup.into())
            .ok()?;
        // Assembly often says only where a function begins and ends, although
        // it moves the stack. Then the instructions know more.
        let says_nothing = row.start_address() == entry.initial_address()
            && row.end_address() == entry.initial_address() + entry.len();
        if says_nothing && step.exact && self.architecture == Architecture::Arm {
            return None;
        }
        let CfaRule::RegisterAndOffset {
            register: base,
            offset,
        } = row.cfa()
        else {
            return None;
        };
        let cfa = step.registers.get(&base.0)?.wrapping_add(*offset as u32);
        step.cfa = Some(cfa);
        let mut caller = HashMap::new();
        let core = self.architecture;
        for number in (0..core.general()).filter(|number| *number != core.pc()) {
            let value = match row.register(gimli::Register(number)) {
                None | Some(RegisterRule::Undefined | RegisterRule::SameValue) => {
                    // The first registers may be changed by any function.
                    match number {
                        _ if core.is_scratch(number) => None,
                        // A function that calls others without saving where it
                        // came from never returns. It is the start of a thread.
                        _ if number == core.link() && !step.exact => None,
                        _ => step.registers.get(&number).copied(),
                    }
                }
                Some(RegisterRule::Offset(offset)) => {
                    let mut bytes = [0; 4];
                    context
                        .memory(cfa.wrapping_add(offset as u32), &mut bytes)
                        .then(|| u32::from_le_bytes(bytes))
                }
                Some(RegisterRule::ValOffset(offset)) => Some(cfa.wrapping_add(offset as u32)),
                Some(RegisterRule::Register(other)) => step.registers.get(&other.0).copied(),
                _ => None,
            };
            if let Some(value) = value {
                caller.insert(number, value);
            }
        }
        caller.insert(core.sp(), cfa);
        Some(caller)
    }
}

/// Reads what the core saved on the stack when the interrupt came. Returns the
/// address of the interrupted instruction.
fn interrupted(
    code: u32,
    registers: &mut HashMap<u16, u32>,
    context: &mut dyn Context,
) -> Option<u32> {
    let thread_stack = code & (1 << 2) != 0;
    let stack = if thread_stack {
        context.register(register::PSP)?
    } else {
        *registers.get(&register::SP)?
    };
    let mut bytes = [0; 32];
    if !context.memory(stack, &mut bytes) {
        return None;
    }
    let word = |index: usize| {
        let bytes = &bytes[index * 4..index * 4 + 4];
        u32::from_le_bytes(bytes.try_into().expect("four bytes"))
    };
    for (index, number) in [0, 1, 2, 3, 12, register::LR].into_iter().enumerate() {
        registers.insert(number, word(index));
    }
    let with_float = code & (1 << 4) == 0;
    let size = if with_float { 0x68 } else { 0x20 };
    // The core keeps the stack aligned to 8 bytes and notes it in the status.
    let padding = if word(7) & (1 << 9) != 0 { 4 } else { 0 };
    registers.insert(register::SP, stack.wrapping_add(size + padding));
    Some(word(6))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Chip(HashMap<u32, u32>, HashMap<u16, u32>);

    impl Context for Chip {
        fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
            data.iter_mut().enumerate().all(|(index, byte)| {
                let address = address + index as u32;
                let word = self.0.get(&(address & !3));
                word.map(|word| *byte = word.to_le_bytes()[address as usize % 4])
                    .is_some()
            })
        }

        fn register(&mut self, number: u16) -> Option<u32> {
            self.1.get(&number).copied()
        }
    }

    /// Says only that a function has 256 bytes from 0x200.
    const EMPTY: [u8; 32] = [
        12, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 2, 0x7C, 14, 0x0C, 13, 0, //
        12, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0,
    ];

    #[test]
    fn looks_behind_a_handler_in_assembly() {
        let symbols = [("start", 0x101), ("broken", 0x201), ("handler", 0x301)];
        let symbols = symbols.into_iter().chain([("wait", 0x401)]);
        let program = Program {
            symbols: symbols
                .map(|(name, start)| (name.to_owned(), start))
                .collect(),
            ..Program::default()
        };
        let memory = [
            // push {r0, lr}, and then a call that returns to 0x306.
            (0x300, 0xF000_B501),
            (0x304, 0xBF00_F87C),
            (0x400, 0xBF00_BF00),
            (0x1000, 7),
            (0x1004, 0xFFFF_FFFD),
            // What the core has saved: r0 to r3, r12, lr, pc, xpsr.
            (0x2000, 0),
            (0x2004, 0),
            (0x2008, 0),
            (0x200C, 0),
            (0x2010, 0),
            (0x2014, 0x111),
            (0x2018, 0x210),
            (0x201C, 0x0100_0000),
        ];
        let registers = [
            (register::SP, 0x1000),
            (register::PSP, 0x2000),
            (register::LR, 0x307),
            (register::PC, 0x402),
        ];
        let frames = program.unwind(&mut Chip(memory.into(), registers.into()));
        let names: Vec<_> = frames.iter().map(|frame| frame.function.as_str()).collect();
        assert_eq!(names, ["wait", "handler", "broken", "start"]);
        let crashed = frames.iter().find(|frame| frame.was_interrupted()).unwrap();
        assert_eq!(
            (crashed.function.as_str(), crashed.address),
            ("broken", 0x210)
        );
    }

    #[test]
    fn finds_the_caller_of_an_assembly_function() {
        finds_the_caller(Vec::new());
        finds_the_caller(EMPTY.into());
    }

    fn finds_the_caller(frames: Vec<u8>) {
        let symbols = [("caller", 0x101), ("strcpy", 0x201)];
        let program = Program {
            symbols: symbols.map(|(name, start)| (name.to_owned(), start)).into(),
            frames,
            ..Program::default()
        };
        // push {r4, r5}, and there the program stands.
        let memory = [(0x200, 0xBF00_B430), (0x1000, 44), (0x1004, 55)];
        let registers = [
            (0, 1),
            (4, 7),
            (5, 7),
            (register::SP, 0x1000),
            (register::LR, 0x111),
            (register::PC, 0x202),
        ];
        let frames = program.unwind(&mut Chip(memory.into(), registers.into()));
        assert_eq!(frames[0].function, "strcpy");
        assert_eq!(frames[0].stack_before(), Some(0x1008));
        let caller = &frames[1];
        assert_eq!(
            (caller.function.as_str(), caller.address),
            ("caller", 0x110)
        );
        assert_eq!(caller.stack_pointer(), Some(0x1008));
        assert_eq!(
            (caller.register(4), caller.register(5)),
            (Some(44), Some(55))
        );
        assert_eq!(caller.register(0), None, "belongs to `strcpy`");
    }
}
