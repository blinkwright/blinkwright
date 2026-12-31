//! What a debugger shows and changes: variables, memory, registers and text.

use super::*;

const FULL: &str = "the stack is nearly full or not known";

/// The variables of a function and of the one that called it. A changed one
/// must be found in the registers or the memory of the chip.
pub fn locals(test: &mut Test) -> Result<Outcome, String> {
    if test.start_line().is_none() {
        return Ok(Outcome::Skipped("the start has no line".into()));
    }
    test.go_to_start()?;
    let frame = |frame| {
        let format = Format::Automatic;
        test.session.call(GetLocals { frame, format })
    };
    let has_number = |one: &&Named| {
        let is_float = ["float", "double"].contains(&one.value.type_name.as_str());
        one.value.writable && one.value.number.is_some() && !is_float
    };
    let found = test.enter(|_, _| Ok(frame(0)?.iter().any(|one| has_number(&one))))?;
    let Some((_, inside)) = found else {
        let why = "no function near the start has a variable with a value";
        return Ok(Outcome::Skipped(why.into()));
    };
    let caller = test.session.call(GetStack {})?;
    let caller = caller.get(1).ok_or("nobody called the function")?;
    let above = frame(1)?;
    let own = frame(0)?;
    let one = own
        .iter()
        .find(has_number)
        .ok_or("the variables have changed")?;
    let old = test.number(&one.name)?;
    let new: u8 = if old == 1.0 { 2 } else { 1 };

    let registers = test.session.call(GetRegisters {})?;
    let assign = |value: String| {
        test.session.call(Assign {
            expression: one.name.clone(),
            value,
            frame: 0,
        })
    };
    assign(new.to_string())?;
    let shown = test.number(&one.name);
    let changed = test.session.call(GetRegisters {})?;
    let is_there = match one.value.address {
        Some(address) => test.read(address, 1)? == [new],
        None => registers
            .iter()
            .zip(&changed)
            .any(|(before, after)| before != after && after.value == u32::from(new)),
    };
    assign(old.to_string())?;
    let name = &one.name;
    if shown? != f64::from(new) || !is_there {
        return Err(format!(
            "{name} was set to {new}, but the chip has not got it"
        ));
    }
    if test.session.call(GetRegisters {})? != registers {
        return Err(format!("{name} was not put back"));
    }
    Ok(Outcome::Passed(format!(
        "{} of {} and {} of {}, changed {name}",
        own.len(),
        place(&inside),
        above.len(),
        caller.function
    )))
}

/// Writes and shows a value by an expression in C while the program runs.
pub fn expressions(test: &mut Test) -> Result<Outcome, String> {
    const VALUE: u32 = 0x1234_5678;
    let Some(address) = test.below_stack(16)? else {
        return Ok(Outcome::Skipped(FULL.into()));
    };
    let before = test.read(address, 4)?;
    test.run_on()?;
    let expression = format!("*(unsigned int *){address:#x}");
    let set = test.session.call(Assign {
        expression: expression.clone(),
        value: format!("{VALUE:#x}"),
        frame: 0,
    });
    let shown = |format| {
        let value = test.session.call(Evaluate {
            format,
            ..evaluate(expression.clone())
        });
        value.map(|value| value.text)
    };
    let shown = [Format::Automatic, Format::Hex, Format::Binary].map(shown);
    let bytes = test.read(address, 4);
    test.halted()?;
    test.write(address, before)?;
    set?;
    if bytes? != VALUE.to_le_bytes() {
        return Err(format!("the RAM at {address:#010x} has not the new value"));
    }
    let wanted = [
        VALUE.to_string(),
        format!("{VALUE:#010x}"),
        format!("{VALUE:#034b}"),
    ];
    for (shown, wanted) in shown.into_iter().zip(wanted) {
        let shown = shown?;
        if shown != wanted {
            return Err(format!("shows {shown} and not {wanted}"));
        }
    }
    let opened = members(test)?;
    Ok(Outcome::Passed(format!(
        "a value in three formats while the program runs{opened}"
    )))
}

/// Opens a structure or an array. Each part must lie in it.
fn members(test: &Test) -> Result<String, String> {
    let statics = test.session.call(ListStatics {})?;
    for one in statics.iter().filter(|one| one.size > 4).take(50) {
        let Ok(value) = test.session.call(evaluate(one.name.clone())) else {
            continue;
        };
        if value.children.is_empty() {
            continue;
        }
        let end = one.address + one.size;
        for child in &value.children {
            let part = test.session.call(evaluate(child.expression.clone()))?;
            if part
                .address
                .is_some_and(|at| !(one.address..end).contains(&at))
            {
                return Err(format!("{} is not in {}", child.expression, one.name));
            }
        }
        let count = value.children.len();
        return Ok(format!(", and {count} parts of {}", one.name));
    }
    Ok(String::new())
}

/// Fills, searches, saves and compares memory.
pub fn memory_tools(test: &mut Test) -> Result<Outcome, String> {
    const LENGTH: u32 = 201;
    const AT: u32 = 101;
    let Some(start) = test.below_stack(LENGTH)? else {
        return Ok(Outcome::Skipped(FULL.into()));
    };
    let before = test.read(start, LENGTH)?;
    let file = std::env::temp_dir().join(format!("board-memory-{}", std::process::id()));
    let result = use_memory(test, start, LENGTH, AT, &file);
    fs::remove_file(&file).ok();
    test.write(start, before)?;
    result?;
    Ok(Outcome::Passed(format!(
        "{LENGTH} bytes at {start:#010x}, and one changed byte was found"
    )))
}

fn use_memory(test: &Test, start: u32, length: u32, at: u32, file: &Path) -> Result<(), String> {
    let address = format!("{start:#x}");
    test.session.call(FillMemory {
        address: address.clone(),
        length,
        data: vec![0xAB, 0xCD],
    })?;
    let filled = test.read(start, length)?;
    if !filled
        .iter()
        .zip([0xAB, 0xCD].iter().cycle())
        .all(|(a, b)| a == b)
    {
        return Err("it was not filled".into());
    }
    test.write(start + at, vec![1, 2, 3])?;
    let found = test.session.call(FindMemory {
        first_only: false,
        address: address.clone(),
        length,
        data: vec![2, 3],
    })?;
    if (&found.found[..], found.end) != (&[start + at + 1], None) {
        return Err(format!("searched two bytes, and found {found:?}"));
    }
    test.session.call(SaveMemory {
        address: address.clone(),
        length,
        file: file.to_owned(),
    })?;
    if fs::read(file).map_err(|error| error.to_string())? != test.read(start, length)? {
        return Err("the file differs from the memory".into());
    }
    let compare = || {
        let (address, file) = (address.clone(), Some(file.to_owned()));
        test.session.call(CompareMemory { address, file })
    };
    let same = compare()?;
    test.write(start + at, vec![9])?;
    let other = compare()?;
    let difference = Difference {
        address: start + at,
        length: 1,
        wanted: vec![1],
        found: vec![9],
    };
    if !same.differences.is_empty() || other.differences != [difference] {
        return Err(format!("compared {same:?} and {other:?}"));
    }
    Ok(())
}

/// How much of the stack was used. Nothing may be written below that.
pub fn stack_use(test: &mut Test) -> Result<Outcome, String> {
    const BELOW: u32 = 32;
    test.halted()?;
    let begin = test.session.call(MeasureStack {})?;
    let (Some(first), Some(_)) = (begin.used, begin.highest) else {
        return Ok(Outcome::Skipped("the stack is not known".into()));
    };
    test.run_on()?;
    test.halted()?;
    let end = test.session.call(GetStackUse { quick: false })?;
    if end.thread != begin.thread {
        return Ok(Outcome::Passed(format!(
            "{first} bytes of {}",
            begin.thread.as_deref().unwrap_or("the program")
        )));
    }
    let highest = end.highest.ok_or("the highest use is not known")?;
    if end.overflow || highest < first || highest > end.top - end.limit {
        return Err(format!("wrong numbers: {end:?}"));
    }
    let edge = (end.top - highest) & !3;
    if edge >= end.limit + BELOW {
        let free = test.read(edge - BELOW, BELOW)?;
        if free.chunks(4).any(|word| word != &free[..4]) {
            return Err(format!("something was written below {edge:#010x}"));
        }
    }
    Ok(Outcome::Passed(format!(
        "{first} bytes at first, {highest} at most, of {}",
        end.top - end.limit
    )))
}

/// The same instructions from the program and from the memory of the chip.
pub fn assembly(test: &mut Test) -> Result<Outcome, String> {
    const LENGTH: u32 = 64;
    let Some(stop) = &test.start else {
        return Ok(Outcome::Skipped("the program did not start".into()));
    };
    let of = |place: u32| {
        let place = format!("{place:#x}");
        test.session.call(GetAssembly { place })
    };
    let program = of(stop.address)?;
    if !program.instructions.iter().any(|one| one.source.is_some()) {
        return Err("no line of the source is shown".into());
    }
    let Some(copy) = test.below_stack(LENGTH)? else {
        return Ok(Outcome::Skipped(FULL.into()));
    };
    let first = program.instructions.first().ok_or("there is no code")?;
    let code = test.read(first.address, LENGTH)?;
    let before = test.read(copy, LENGTH)?;
    test.write(copy, code)?;
    let seen = of(copy);
    test.write(copy, before)?;
    let seen = seen?.instructions;
    // The last one can be cut off.
    let whole = |one: &&Instruction| one.address + 4 <= first.address + LENGTH;
    let whole: Vec<_> = program.instructions.iter().take_while(whole).collect();
    let texts = |one: &Instruction| (one.code.clone(), one.name.clone());
    for (wanted, found) in whole.iter().zip(&seen) {
        if texts(wanted) != texts(found) {
            return Err(format!(
                "at {:#010x} is {} {}, and not {} {}",
                wanted.address, found.code, found.name, wanted.code, wanted.name
            ));
        }
    }
    let count = whole.len().min(seen.len());
    if count < 4 {
        return Err(format!("only {count} instructions were read from the chip"));
    }
    Ok(Outcome::Passed(format!(
        "{count} instructions of {} are the same on the chip",
        program.function.as_deref().unwrap_or("the start")
    )))
}

/// Registers that change nothing while the program is halted: a timer compares
/// with them, or they only keep a number for the program.
const HARMLESS: [&str; 5] = [
    "TIM2.CCR1",
    "TIMER1.CC[0]",
    "WATCHDOG.SCRATCH0",
    "LP_AON.STORE0",
    "RTC_CNTL.STORE0",
];

/// Changes a register of a peripheral by its name, and puts it back.
pub fn peripheral_edit(test: &mut Test) -> Result<Outcome, String> {
    const VALUE: u32 = 0x1234;
    let mut known = None;
    for path in HARMLESS {
        let text = path.to_owned();
        let Ok(found) = test.session.call(FindRegisters { text }) else {
            return Ok(Outcome::Skipped("there is no description".into()));
        };
        let same = |one: &RegisterEntry| one.path.eq_ignore_ascii_case(path);
        known = known.or(found.into_iter().find(same));
    }
    let Some(RegisterEntry { path, address, .. }) = known else {
        let why = "no register is known here that can be changed without harm";
        return Ok(Outcome::Skipped(why.into()));
    };
    // The program must have switched its peripheral on.
    test.run_on()?;
    test.halted()?;
    let old = test.read(address, 4)?;
    test.write(address, VALUE.to_le_bytes().into())?;
    let takes = test.read(address, 4)? == VALUE.to_le_bytes();
    test.write(address, old.clone())?;
    if !takes {
        return Ok(Outcome::Skipped(format!("the program does not use {path}")));
    }
    let (name, register) = path
        .split_once('.')
        .ok_or("a register without a peripheral")?;
    let value = format!("{VALUE:#x}");
    let set = test.session.call(WritePeripheral {
        path: path.clone(),
        value,
    });
    let bytes = test.read(address, 4);
    let shown = test.session.call(ReadPeripheral { path: path.clone() });
    test.write(address, old)?;
    set?;
    let shown = shown?;
    let shown = shown.iter().find(|one| one.name == register);
    if bytes? != VALUE.to_le_bytes() || shown.and_then(|one| one.value) != Some(VALUE) {
        return Err(format!("{path} was set to {VALUE:#x}, but has {shown:?}"));
    }
    let count = test
        .session
        .call(DescribePeripheral { name: name.into() })?;
    Ok(Outcome::Passed(format!(
        "{path}, one of {} registers",
        count.len()
    )))
}

/// Finds the build and the commit of the program on the chip.
pub fn origin(test: &mut Test) -> Result<Outcome, String> {
    let origin = test.session.call(IdentifyProgram {})?;
    if !origin.known {
        let why = "this computer does not remember the build";
        return Ok(Outcome::Skipped(why.into()));
    }
    if !origin.is_current || origin.is_empty {
        return Err(format!("it was taken for another program: {origin:?}"));
    }
    let commit = origin.commit.map(|one| one.id);
    let commit = commit.map_or("no commit".into(), |id| format!("commit {id:.8}"));
    Ok(Outcome::Passed(format!(
        "{commit}, {} files changed",
        origin.number_changed
    )))
}

/// Text that the program writes into its RAM for the debugger.
pub fn log(test: &mut Test) -> Result<Outcome, String> {
    if !test.has("_SEGGER_RTT")? {
        return Ok(Outcome::Skipped("the program does not use RTT".into()));
    }
    test.halted()?;
    test.session.forget_events();
    test.session.call(Run {})?;
    let text = test.printed(|text| text.contains('\n'))?;
    Ok(Outcome::Passed(format!("`{}`", text.trim())))
}

/// Text that the program sends by stopping at a special breakpoint. The
/// programs of `firmware/boards` do so when this variable is set.
pub fn semihosting(test: &mut Test) -> Result<Outcome, String> {
    const WISH: &str = "semihosting_now";
    const TEXT: &str = "through the debugger\n";
    if !test.has(WISH)? {
        return Ok(Outcome::Skipped(format!("the program has no `{WISH}`")));
    }
    test.halted()?;
    test.session.call(Assign {
        expression: WISH.into(),
        value: "1".into(),
        frame: 0,
    })?;
    test.session.forget_events();
    test.session.call(Run {})?;
    let text = test.printed(|text| text.contains(TEXT))?;
    test.run_on()?;
    Ok(Outcome::Passed(format!("`{}`", text.trim())))
}

/// A saved state shows the same as the chip.
pub fn saved_state(test: &mut Test) -> Result<Outcome, String> {
    if !test.connection.as_ref().is_some_and(is_arm) {
        return Ok(Outcome::Skipped("only for Arm cores so far".into()));
    }
    test.halted()?;
    let look = || {
        let registers = test.session.call(GetRegisters {})?;
        let stack = registers.iter().find(|one| one.name == "sp");
        let stack = stack.ok_or("there is no stack pointer")?.value;
        Ok::<_, String>((
            registers,
            test.read(stack, 32)?,
            test.session.call(GetStack {})?,
            test.session.call(GetLocals {
                frame: 0,
                format: Format::Automatic,
            })?,
            test.session.call(GetAssembly {
                place: String::new(),
            })?,
        ))
    };
    let before = look()?;
    let name = format!("board-{}.bwstate", std::process::id());
    let file = std::env::temp_dir().join(name);
    let result = (|| {
        test.session.call(SaveState { file: file.clone() })?;
        test.session.call(OpenState { file: file.clone() })?;
        look()
    })();
    fs::remove_file(&file).ok();
    test.session.call(Disconnect {})?;
    let after = result?;
    if after.0 != before.0 {
        return Err("the registers are not the same".into());
    }
    if after != before {
        return Err("the functions, variables or bytes are not the same".into());
    }
    program(test)?;
    Ok(Outcome::Passed(format!(
        "{} registers and {} functions are the same without the chip",
        before.0.len(),
        before.2.len()
    )))
}

fn is_arm(connection: &Connection) -> bool {
    connection.core.starts_with("Cortex")
}

impl Test<'_> {
    /// Whether the program has a variable with this name.
    pub(super) fn has(&self, name: &str) -> Result<bool, String> {
        let statics = self.session.call(ListStatics {})?;
        Ok(statics.iter().any(|one| one.name == name))
    }

    /// Waits for text of the program.
    fn printed(&self, is_enough: impl Fn(&str) -> bool) -> Result<String, String> {
        let end = Instant::now() + STEP_TIME;
        let mut text = String::new();
        while !is_enough(&text) {
            match self.session.event(Some(end))? {
                Some(Event::Log(log)) => text += &log.text,
                Some(Event::State(state @ State::Halted(_))) => {
                    return Err(format!("the program stopped: {}", describe(&state)));
                }
                Some(_) => {}
                None => return Err(format!("only this text arrived: `{text}`")),
            }
        }
        Ok(text)
    }
}
