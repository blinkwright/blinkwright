//! Reads the two programs in `tests/data`, built from the same source without
//! and with optimisation.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use symbols::{Context, Format, Frame, Program, Write, register};

/// Memory and registers of a chip that stands still.
struct Chip {
    memory: HashMap<u32, u8>,
    registers: HashMap<u16, u32>,
}

impl Context for Chip {
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        for (index, byte) in data.iter_mut().enumerate() {
            match self.memory.get(&(address + index as u32)) {
                Some(value) => *byte = *value,
                None => return false,
            }
        }
        true
    }

    fn register(&mut self, number: u16) -> Option<u32> {
        self.registers.get(&number).copied()
    }
}

impl Chip {
    fn new() -> Self {
        Self {
            memory: (0x2001_0000..0x2002_0000).map(|a| (a, 0)).collect(),
            registers: (0..16).map(|number| (number, 0)).collect(),
        }
    }

    fn store(&mut self, address: u32, value: u32) {
        for (index, byte) in value.to_le_bytes().into_iter().enumerate() {
            self.memory.insert(address + index as u32, byte);
        }
    }
}

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn program(name: &str) -> Program {
    Program::load(&data(name)).unwrap().0
}

/// The initial content of the variables, as the file has it.
fn loaded(name: &str) -> Chip {
    use object::{Object, ObjectSegment};
    let mut chip = Chip::new();
    let bytes = std::fs::read(data(name)).unwrap();
    for segment in object::File::parse(&*bytes).unwrap().segments() {
        let content = segment.data().unwrap();
        for offset in 0..segment.size() {
            let byte = content.get(offset as usize).copied().unwrap_or(0);
            let address = (segment.address() + offset) as u32;
            chip.memory.insert(address, byte);
        }
    }
    chip
}

fn line_of(text: &str) -> u32 {
    let source = std::fs::read_to_string(data("sample.c")).unwrap();
    let index = source.lines().position(|line| line.contains(text));
    index.unwrap() as u32 + 1
}

/// What is shown for an expression.
fn show(program: &Program, chip: &mut Chip, frame: Option<&Frame>, expression: &str) -> String {
    let place = program.place(expression, frame, chip).unwrap();
    let value = program.value(expression, &place, Format::Automatic, frame, chip);
    value.unwrap().text
}

/// Stopped in `inner` of the program without optimisation, called by `outer`.
fn stopped() -> (Program, Chip, Vec<Frame>) {
    let program = program("sample-O0.elf");
    let mut chip = loaded("sample-O0.elf");
    let line = program
        .resolve_line(Path::new("/sample/sample.c"), line_of("sum += square;"))
        .unwrap();
    let sp = 0x2001_F000;
    chip.registers.insert(register::SP, sp);
    chip.registers.insert(7, sp);
    chip.registers.insert(register::PC, line.addresses[0]);
    // Variables of `inner`.
    chip.store(sp + 4, 100);
    chip.store(sp + 28, 101);
    chip.store(sp + 24, 2);
    chip.store(sp + 20, 4);
    // `inner` saved r7 above its variables, 36 bytes further.
    let outer_sp = sp + 40;
    chip.store(sp + 36, outer_sp);
    let call = program
        .resolve_line(Path::new("/sample/sample.c"), line_of("local += inner"))
        .unwrap();
    // The instruction after the call.
    chip.registers
        .insert(register::LR, (call.addresses[0] + 10) | 1);
    // Variables of `outer`, then r7 and the return address.
    let channels = program.symbol("channels").unwrap();
    chip.store(outer_sp + 4, channels + 16);
    chip.store(outer_sp + 12, 99);
    chip.store(outer_sp + 16, 0x2001_FFF0);
    let call = program
        .resolve_line(Path::new("/sample/sample.c"), line_of("outer(&channels"))
        .unwrap();
    chip.store(outer_sp + 20, (call.addresses[0] + 6) | 1);
    let frames = program.unwind(&mut chip);
    (program, chip, frames)
}

/// A probe finds the program in the RAM of a chip by it.
#[test]
fn knows_where_the_program_begins() {
    let (address, code) = program("sample-O0.elf").entry().unwrap();
    assert_eq!(address, 0x0800_01A0);
    assert_eq!(code.len(), 16);
    assert_eq!(Program::empty().entry(), None);
}

#[test]
fn finds_lines() {
    let program = program("sample-O0.elf");
    let file = Path::new("/sample/sample.c");
    let line = line_of("uint32_t sum = argument;");
    let found = program.resolve_line(file, line).unwrap();
    assert_eq!((found.line, found.addresses.len()), (line, 1));
    let location = program.location(found.addresses[0]).unwrap();
    assert_eq!((location.file.as_path(), location.line), (file, line));
    assert!(program.starts_statement(found.addresses[0]));
    assert!(!program.starts_statement(found.addresses[0] + 2));

    // The variables of a function are ready only at its first statement.
    let bracket = line_of("uint32_t inner(uint32_t argument)") + 1;
    assert_eq!(program.resolve_line(file, bracket).unwrap().line, line);
    // Nothing follows the last line.
    assert_eq!(program.resolve_line(file, 1000), None);
    // Declarations far from code do not move to the next function.
    assert_eq!(program.resolve_line(file, line_of("float gain;")), None);

    // The same file on another computer.
    let moved = Path::new("/home/someone/project/sample/sample.c");
    assert_eq!(program.resolve_line(moved, line), Some(found));
    assert_eq!(program.resolve_line(Path::new("/x/other.c"), line), None);
}

#[test]
fn skips_the_prologue() {
    let program = program("sample-O0.elf");
    let inner = program.symbol("inner").unwrap();
    let range = program.function_range(inner).unwrap();
    let start = program.after_prologue(&range);
    let line = program.location(start).unwrap().line;
    assert_eq!(line, line_of("uint32_t sum = argument;"));
}

#[test]
fn shows_types_of_all_kinds() {
    let program = program("sample-O0.elf");
    let mut chip = loaded("sample-O0.elf");
    let mut show = |expression: &str| show(&program, &mut chip, None, expression);
    assert_eq!(show("channels[1].gain"), "1.5");
    assert_eq!(show("channels[1].low"), "5");
    assert_eq!(show("channels[1].signed_bits"), "-2");
    assert_eq!(show("channels[1].raw"), 0x0403_0201.to_string());
    assert_eq!(show("channels[1].parts[2]"), "3");
    assert_eq!(show("channels[1].mode"), "MODE_ON");
    assert_eq!(show("channels[0].mode"), "MODE_OFF");
    assert_eq!(show("channels"), "3 elements");
    assert_eq!(show("first.next->values[1][2]"), "-6");
    assert_eq!(show("(*first.next).values[0][1]"), "2");
    assert!(show("second.name").ends_with(" \"second\""));
    assert!(show("first.next").ends_with(" second"));
    let total = program.symbol("total").unwrap();
    assert_eq!(show("&total"), format!("{total:#010x} total"));
    assert_eq!(show("*(uint8_t *)channels"), "0");
    assert_eq!(
        show(&format!("*(uint32_t *){:#x}", 0x0800_0000)),
        "537001984"
    );
}

#[test]
fn explains_wrong_expressions() {
    let program = program("sample-O0.elf");
    let mut chip = loaded("sample-O0.elf");
    let mut wrong = |expression: &str| {
        let place = program.place(expression, None, &mut chip);
        place.unwrap_err().to_string()
    };
    assert_eq!(wrong("nothing"), "there is no variable `nothing` here");
    assert_eq!(wrong("channels[7]"), "the last element is 2");
    assert_eq!(
        wrong("first.next.name"),
        "this is a pointer: write `->name`"
    );
    assert_eq!(wrong("first.other"), "`node` has no member `other`");
    assert_eq!(
        wrong("first."),
        "the name of a member is missing in `first.`"
    );
    assert_eq!(wrong("total total"), "unexpected `total` in `total total`");
    assert_eq!(wrong(""), "type the name of a variable");
}

#[test]
fn lists_members_with_their_expressions() {
    let program = program("sample-O0.elf");
    let mut chip = loaded("sample-O0.elf");
    let mut children = |expression: &str| {
        let place = program.place(expression, None, &mut chip).unwrap();
        let value = program.value(expression, &place, Format::Automatic, None, &mut chip);
        let children = value.unwrap().children;
        children
            .into_iter()
            .map(|c| c.expression)
            .collect::<Vec<_>>()
    };
    // The members of the union without a name are direct members.
    assert_eq!(
        children("channels[1]"),
        [
            "channels[1].gain",
            "channels[1].low",
            "channels[1].signed_bits",
            "channels[1].raw",
            "channels[1].parts",
            "channels[1].mode"
        ]
    );
    assert_eq!(children("first.next")[0], "first.next->next");
    assert_eq!(children("*first.next")[0], "(*first.next).next");
    assert_eq!(
        children("first.values"),
        ["first.values[0]", "first.values[1]"]
    );
}

#[test]
fn changes_values() {
    let program = program("sample-O0.elf");
    let mut chip = loaded("sample-O0.elf");
    let mut assign = |expression: &str, text: &str| {
        let place = program.place(expression, None, &mut chip).unwrap();
        program.assign(&place, text, None, &mut chip)
    };
    let channels = program.symbol("channels").unwrap();
    let at = channels + 16;
    let write = |offset, bytes: &[u8]| Ok(Write::Memory(at + offset, bytes.to_vec()));
    assert_eq!(
        assign("channels[1].gain", "2"),
        write(0, &2f32.to_le_bytes())
    );
    assert_eq!(
        assign("channels[1].raw", "0x10"),
        write(8, &[0x10, 0, 0, 0])
    );
    assert_eq!(assign("channels[1].mode", "MODE_ON"), write(12, &[5]));
    // -2 in bits 3 to 6 stays, and bits 0 to 2 change from 5 to 1.
    assert_eq!(assign("channels[1].low", "1"), write(4, &[0b0111_0001]));
    assert_eq!(assign("first.values[0][0]", "-2"), {
        let address = program.symbol("first").unwrap() + 4;
        Ok(Write::Memory(address, vec![0xFE, 0xFF]))
    });
    assert_eq!(assign("$r3", "7"), Ok(Write::Register(3, 7)));
    assert!(assign("channels[1].low", "8").is_err());
    assert!(assign("channels[1]", "8").is_err());
    assert!(assign("total", "fast").is_err());
}

#[test]
fn finds_calling_functions_and_their_variables() {
    let (program, mut chip, frames) = stopped();
    let names: Vec<_> = frames.iter().map(|f| f.function.as_str()).collect();
    assert_eq!(names, ["inner", "outer", "Reset_Handler"]);
    let lines: Vec<_> = frames
        .iter()
        .map(|f| f.location.as_ref().unwrap().line)
        .collect();
    assert_eq!(
        lines,
        [
            line_of("sum += square;"),
            line_of("local += inner"),
            line_of("outer(&channels[1]);")
        ]
    );

    let inner = Some(&frames[0]);
    let mut locals = program.locals(&frames[0]);
    locals.sort();
    assert_eq!(locals, ["argument", "i", "square", "sum"]);
    assert_eq!(show(&program, &mut chip, inner, "argument"), "100");
    assert_eq!(show(&program, &mut chip, inner, "sum"), "101");
    assert_eq!(show(&program, &mut chip, inner, "square"), "4");

    let outer = Some(&frames[1]);
    assert_eq!(program.locals(&frames[1]), ["channel", "local"]);
    assert_eq!(show(&program, &mut chip, outer, "local"), "99");
    assert_eq!(show(&program, &mut chip, outer, "channel->gain"), "1.5");
    // Variables of one function are unknown in the other.
    assert!(program.place("sum", outer, &mut chip).is_err());
}

#[test]
fn looks_behind_an_interrupt() {
    let (program, mut chip, before) = stopped();
    let pc = before[0].address;
    // The core saves eight words, then enters the handler.
    let sp = 0x2001_F000 - 32;
    for (index, value) in [0, 0, 0, 0, 0, chip.registers[&14], pc, 0x0100_0000]
        .into_iter()
        .enumerate()
    {
        chip.store(sp + index as u32 * 4, value);
    }
    let handler = program.symbol("SysTick_Handler").unwrap();
    chip.registers.insert(register::SP, sp);
    chip.registers.insert(register::MSP, sp);
    chip.registers.insert(register::PC, handler);
    chip.registers.insert(register::LR, 0xFFFF_FFF9);
    let frames = program.unwind(&mut chip);
    let names: Vec<_> = frames.iter().map(|f| f.function.as_str()).collect();
    assert_eq!(
        names,
        ["SysTick_Handler", "inner", "outer", "Reset_Handler"]
    );
    assert_eq!(frames[1].address, pc);
    assert_eq!(show(&program, &mut chip, Some(&frames[1]), "sum"), "101");
}

#[test]
fn understands_optimised_programs() {
    let program = program("sample-O2.elf");
    let mut chip = loaded("sample-O2.elf");
    // `twice` has no code of its own: the compiler placed it inside `inner`.
    let line = line_of("total += result;");
    let file = Path::new("/sample/sample.c");
    let found = program.resolve_line(file, line).unwrap();
    assert_eq!(found.line, line);
    chip.registers.insert(register::PC, found.addresses[0]);
    chip.registers.insert(register::SP, 0x2001_F000);
    let outer = program.symbol("outer").unwrap();
    chip.registers.insert(register::LR, (outer + 10) | 1);
    let frames = program.unwind(&mut chip);
    let names: Vec<_> = frames.iter().take(3).map(|f| f.function.as_str()).collect();
    assert_eq!(names, ["twice", "inner", "outer"]);
    assert_eq!(
        frames[1].location.as_ref().unwrap().line,
        line_of("return twice(sum);")
    );
    // Every variable is either shown or said to be missing, without an error.
    for frame in frames.iter().take(3) {
        for name in program.locals(frame) {
            assert!(!show(&program, &mut chip, Some(frame), &name).is_empty());
        }
    }
}

#[test]
fn names_addresses() {
    let program = program("sample-O0.elf");
    let inner = program.symbol("inner").unwrap();
    assert_eq!(program.symbol_at(inner + 4), Some(("inner", 4)));
    let channels = program.symbol("channels").unwrap();
    assert_eq!(program.symbol_at(channels + 20), Some(("channels", 20)));
    assert_eq!(program.symbol_at(0x4000_0000), None);
    let statics = program.statics();
    let names: Vec<_> = statics.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "callback", "channels", "first", "second", "total", "vectors"
        ]
    );
    assert_eq!(
        (statics[1].type_name.as_str(), statics[1].size),
        ("channel_t[3]", 48)
    );
}

#[test]
fn shows_memory_as_variables() {
    let program = program("sample-O0.elf");
    let mut chip = loaded("sample-O0.elf");
    let channels = program.symbol("channels").unwrap();
    let mut read = |address: u32, length: usize| {
        let mut data = vec![0; length];
        assert!(chip.memory(address, &mut data));
        program.cells(address, &data, Format::Automatic, &mut chip)
    };
    let cells = read(channels + 16, 16);
    let shown: Vec<_> = cells
        .iter()
        .map(|cell| {
            (
                cell.name.as_str(),
                cell.address - channels,
                cell.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("channels[1].gain", 16, "1.5"),
            ("channels[1].low", 20, "5"),
            ("channels[1].signed_bits", 20, "-2"),
            ("", 21, "00 00 00"),
            ("channels[1].raw", 24, "67305985"),
            ("channels[1].parts[0]", 24, "1"),
            ("channels[1].parts[1]", 25, "2"),
            ("channels[1].parts[2]", 26, "3"),
            ("channels[1].parts[3]", 27, "4"),
            ("channels[1].mode", 28, "MODE_ON"),
            ("", 29, "00 00 00"),
        ]
    );
    // A part that begins before the range is shown as a whole.
    let middle = read(channels + 18, 4);
    assert_eq!(
        (middle[0].address, middle[0].text.as_str()),
        (channels + 16, "1.5")
    );
    // Two dimensions, a negative number and a text behind a pointer.
    let second = program.symbol("second").unwrap();
    let cells = read(second, 20);
    let text = |name: &str| cells.iter().find(|c| c.name == name).unwrap().text.clone();
    assert_eq!(text("second.values[1][2]"), "-6");
    assert!(text("second.name").ends_with("\"second\""));
    // Every name is an expression that leads to the same place.
    for cell in cells.iter().filter(|cell| !cell.name.is_empty()) {
        let place = program.place(&cell.name, None, &mut Chip::new()).unwrap();
        assert_eq!(place.address(), Some(cell.address), "{}", cell.name);
    }
}

#[test]
fn finds_variables_of_a_structure() {
    let program = program("sample-O0.elf");
    let mut found = program.instances(&["node"]);
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let found: Vec<_> = found
        .iter()
        .map(|one| (one.name.as_str(), one.address, one.is_pointer))
        .collect();
    let address = |name: &str| program.symbol(name).unwrap();
    assert_eq!(
        found,
        [
            ("first", address("first"), false),
            ("second", address("second"), false)
        ]
    );
    assert!(program.instances(&["other"]).is_empty());
}

#[test]
fn memory_without_variables_is_one_gap() {
    let mut chip = Chip::new();
    let cells = Program::empty().cells(u32::MAX - 15, &[7; 16], Format::Automatic, &mut chip);
    assert_eq!(cells.len(), 1);
    assert_eq!((cells[0].size, cells[0].address), (16, u32::MAX - 15));
    assert_eq!(cells[0].text, "07 07 07 07 07 07 07 07 …");
}

#[test]
fn reads_memory_without_a_program() {
    let program = Program::empty();
    let mut chip = Chip::new();
    chip.store(0x2001_0000, 42);
    let text = show(&program, &mut chip, None, "*(uint32_t *)0x20010000");
    assert_eq!(text, "42");
    assert!(!program.has_debug_information());
}

#[test]
fn knows_what_comes_after_a_line() {
    let program = program("sample-O0.elf");
    let line = |text: &str| {
        let file = Path::new("/sample/sample.c");
        let found = program.resolve_line(file, line_of(text)).unwrap();
        found.addresses[0]
    };
    let after = program.next_line(line("uint32_t square")).unwrap();
    assert_eq!(after, line("sum += square;"));
    assert_eq!(program.inline_depth(line("sum += square;")), 0);
    assert_eq!(program.inline_depth(line("total += result;")), 1);
}

#[test]
fn decides_conditions() {
    let (program, mut chip, frames) = stopped();
    let inner = Some(&frames[0]);
    let mut decide = |text: &str| program.condition(text, inner, &mut chip);
    for (text, expected) in [
        ("sum == 101", true),
        ("sum != 101 || square == 4", true),
        ("sum - argument * 2 + 99 == 0", true),
        ("(sum + 1) % 2 == 0 && !(i > 2)", true),
        ("sum & 1 << 1", false),
        ("sum&&i", true),
        ("i >= 2u && i <= 0x2", true),
        ("-1 < i", true),
        ("channels[1].gain > 1.4f", true),
        ("channels[1].gain*2 == 3.0", true),
        ("channels[1].mode == MODE_ON", true),
        ("channels[1].signed_bits < -1", true),
        ("*(uint8_t *)second.name == 's'", true),
        ("(*first.next).values[0][1] == 2", true),
        ("1e-3 < 0.5", true),
        // The right side would fail, but it does not matter.
        ("second.next && second.next->next->next == 5", false),
        ("total == 1 && 1 / total", false),
    ] {
        assert_eq!(decide(text), Ok(expected), "{text}");
    }
    let mut wrong = |text: &str| decide(text).unwrap_err().to_string();
    assert_eq!(wrong("sum = 3"), "use `==` to compare");
    assert_eq!(
        wrong("sum == nothing"),
        "there is no variable `nothing` here"
    );
    assert_eq!(wrong("sum == 1 &"), "a name is missing in ``");
    assert_eq!(wrong("1 / 0"), "division by zero");
    assert_eq!(wrong("(sum == 1"), "`)` is missing");
    assert_eq!(wrong("channels[1].gain & 1"), "`&` needs whole numbers");
    assert_eq!(wrong("channels[1]"), "a whole number is needed here");
}

#[test]
fn finds_mistakes_before_the_program_runs() {
    let (program, _, frames) = stopped();
    let here = Some(frames[0].address);
    let check = |text: &str| program.check_condition(text, here).is_ok();
    assert!(check("sum > 100 && 5 / square"));
    assert!(check("first.next->next->next == 0"));
    // `sum` exists only in this function.
    assert!(!check("local == 1"));
    assert!(program.check_condition("sum == 1", None).is_err());
    assert!(program.check_condition("total == 1", None).is_ok());
    assert!(program.check_message("at {sum} and {i + 1}", here).is_ok());
    assert!(program.check_message("at {sum", here).is_err());
    assert!(program.check_message("at {some}", here).is_err());
    assert!(program.check_message("at {sum,octal}", here).is_err());

    assert!(program.fixed_place("channels[1].gain").unwrap().is_fixed());
    assert!(program.fixed_place("*(uint32_t *)0x40020C14").is_ok());
    assert!(program.fixed_place("first.next->name").is_err());
}

#[test]
fn fills_messages() {
    let (program, mut chip, frames) = stopped();
    let inner = Some(&frames[0]);
    let mut fill = |text: &str| program.fill(text, inner, &mut chip);
    assert_eq!(fill("sum {sum}, {sum,hex}"), "sum 101, 0x00000065");
    assert_eq!(fill("{i + square} of {{x}}"), "6 of {x}");
    assert_eq!(fill("gain {channels[1].gain}"), "gain 1.5");
    assert_eq!(fill("{other}"), "<there is no variable `other` here>");
}

/// Clang keeps addresses in a table, and counts from the first of several
/// variables that it has put together.
#[test]
fn finds_variables_of_clang() {
    let program = program("sample-clang-O2.elf");
    let mut chip = loaded("sample-clang-O2.elf");
    for (expression, expected) in [
        ("channels[1].gain", "1.5"),
        ("channels[1].signed_bits", "-2"),
        ("second.values[1][2]", "-6"),
        ("channels[1].raw", "67305985"),
        ("total", "0"),
    ] {
        let found = show(&program, &mut chip, None, expression);
        assert!(found.contains(expected), "{expression}: {found}");
    }
    // `callback` and `total` are one block, as are `second` and `channels`.
    let statics = program.statics();
    let place = |name: &str| statics.iter().find(|one| one.name == name).unwrap().address;
    assert_eq!(place("callback"), place("total") + 4);
    assert_eq!(place("channels"), place("second") + 20);
}

/// The Pico SDK keeps functions among the variables, so the linker marks all of
/// them as code that nothing changes.
#[test]
fn knows_variables_that_are_marked_as_code() {
    let mut elf = std::fs::read(data("sample-O0.elf")).unwrap();
    let word = |elf: &[u8], at: usize| u32::from_le_bytes(elf[at..at + 4].try_into().unwrap());
    let half = |elf: &[u8], at: usize| usize::from(u16::from_le_bytes([elf[at], elf[at + 1]]));
    let mut set = |at: usize, value: u32| elf[at..at + 4].copy_from_slice(&value.to_le_bytes());
    const VARIABLES: u32 = 0x2000_0000;
    let original = std::fs::read(data("sample-O0.elf")).unwrap();
    // Loaded into the flash, and copied from there: readable, writable, code.
    let segments = word(&original, 28) as usize;
    for header in (0..half(&original, 44)).map(|index| segments + index * 32) {
        if word(&original, header + 8) == VARIABLES {
            set(header + 12, 0x0800_1000);
            set(header + 24, 7);
        }
    }
    // The section `.data` has the flags of code, without the one for writing.
    let sections = word(&original, 32) as usize;
    for header in (0..half(&original, 48)).map(|index| sections + index * 40) {
        if word(&original, header + 12) == VARIABLES && word(&original, header + 4) == 1 {
            set(header + 8, 6);
        }
    }
    let program = Program::parse(&elf).unwrap();
    let fixed = program.sections();
    assert!(!fixed.is_empty() && fixed.iter().all(|(start, _)| *start < VARIABLES));
    let ranges = program.data_ranges();
    assert!(ranges.iter().any(|range| range.contains(&VARIABLES)));
    // The functions among them can still be found.
    assert!(program.code_around(VARIABLES).is_some());
}
