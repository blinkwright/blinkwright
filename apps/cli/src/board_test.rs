//! Tests the functions of the debugger on the connected board, one by one.
//! `hardware.toml` in the repository keeps the results.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};

use api::*;
use serde::Serialize;

use crate::{STEP_TIME, Session, output, print_json, print_line};

mod control;
mod inspect;

/// How long the program runs before something is expected of it.
const WHILE: Duration = Duration::from_millis(500);
/// Enough to find one that changes, and quick also with a slow probe.
const MOST_VARIABLES: usize = 200;

enum Outcome {
    Passed(String),
    /// Not possible with this chip, probe or program.
    Skipped(String),
}

/// The speed of SWO depends on that of the core.
const NO_CLOCK: &str = "the program has no `SystemCoreClock`, and the project no `core_clock_hz`";

type Check = fn(&mut Test) -> Result<Outcome, String>;

/// The names are those in `hardware.toml`. The order matters: later checks use
/// what earlier ones leave behind.
const CHECKS: [(&str, Check); 46] = [
    ("program", program),
    ("verify", verify),
    ("registers", registers),
    ("memory", memory),
    ("step", step),
    ("stack", stack),
    ("breakpoint", breakpoint),
    ("steps", control::steps),
    ("locals", inspect::locals),
    ("live", live),
    ("live-pace", live_pace),
    ("live-memory", live_memory),
    ("expressions", inspect::expressions),
    ("watchpoint", watchpoint),
    ("busy-breakpoint", busy_breakpoint),
    ("conditions", control::conditions),
    ("messages", control::messages),
    ("places", control::places),
    ("many-breakpoints", many_breakpoints),
    ("halt", halt),
    ("memory-tools", inspect::memory_tools),
    ("stack-use", inspect::stack_use),
    ("assembly", inspect::assembly),
    ("threads", threads),
    ("cores", cores),
    ("peripherals", peripherals),
    ("peripheral-edit", inspect::peripheral_edit),
    ("options", options),
    ("swo", swo),
    ("accesses", accesses),
    ("timeline", timeline),
    ("restart", restart),
    ("origin", inspect::origin),
    ("log", inspect::log),
    ("semihosting", inspect::semihosting),
    ("saved-state", inspect::saved_state),
    ("stop", control::stop),
    ("fault", fault),
    ("reset", reset),
    ("start-breakpoint", start_breakpoint),
    ("start-memory", start_memory),
    ("swo-left", swo_left),
    ("attach-memory", attach_memory),
    ("attach", attach),
    ("find-target", find_target),
    ("serial-reset", serial_reset),
];

struct Test<'a> {
    session: &'a Session,
    connection: Option<Connection>,
    /// Where the program stopped at first.
    start: Option<Stop>,
    /// The first bytes of the program there. Read later, they could be wrong for
    /// the reason that a check looks for.
    code: Vec<u8>,
    /// A variable that the running program changes.
    changing: Option<Static>,
    /// The instruction that changes it.
    busy: Option<u32>,
    /// A line of that function which runs often.
    busy_line: Option<Location>,
}

/// One entry of `hardware.toml`.
#[derive(Default, Serialize)]
struct Record {
    setup: String,
    board: String,
    date: String,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    computer: String,
    chip: String,
    probe: String,
    speed_khz: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    voltage_mv: Option<u32>,
    passed: Vec<String>,
    /// With the reason.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    failed: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    skipped: BTreeMap<String, String>,
}

/// Where a result goes.
pub struct Target {
    pub file: PathBuf,
    pub setup: String,
    pub board: String,
}

impl Session {
    /// Returns false if a check failed.
    pub fn test_board(&self, target: Option<Target>) -> Result<bool, String> {
        if let Some(target) = &target {
            // A wrong name should not show up only after the test.
            check_setup(target)?;
        }
        let status = self.call(GetStatus {})?;
        let breakpoints = self.call(ListBreakpoints {})?;
        let watchpoints = self.call(ListWatchpoints {})?;
        let mut files: BTreeMap<PathBuf, Vec<LineBreakpoint>> = BTreeMap::new();
        for one in breakpoints {
            let (line, rule) = (one.line, one.rule);
            let lines = files.entry(one.file).or_default();
            lines.push(LineBreakpoint { line, rule });
        }
        // Those of the user would stop the program at other places.
        for file in files.keys() {
            self.set_lines(file, Vec::new())?;
        }
        self.call(SetWatchpoints {
            watchpoints: Vec::new(),
        })?;

        let mut test = Test {
            session: self,
            connection: None,
            start: None,
            code: Vec::new(),
            changing: None,
            busy: None,
            busy_line: None,
        };
        let mut record = test.run();

        for (file, lines) in files {
            self.set_lines(&file, lines)?;
        }
        let watchpoints = watchpoints.into_iter().map(|one| one.watchpoint);
        self.call(SetWatchpoints {
            watchpoints: watchpoints.collect(),
        })?;

        record.version = status.version;
        record.commit = status.commit;
        record.chip = status.chip;
        record.date = today();
        record.computer = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        if let Some(connection) = test.connection {
            if target.is_some() && is_emulated(Some(&connection)) {
                return Err("only the results of real boards are recorded".into());
            }
            record.probe = connection.description;
            record.speed_khz = connection.speed_khz;
            record.voltage_mv = connection.voltage_mv;
        }
        if let Some(target) = target {
            record.setup = target.setup;
            record.board = target.board;
            append(&target.file, &record)?;
        }
        if self.json {
            print_json(&record);
        } else {
            let (passed, failed) = (record.passed.len(), record.failed.len());
            let skipped = record.skipped.len();
            print_line(&format!(
                "\n{passed} passed, {failed} failed, {skipped} skipped"
            ));
        }
        Ok(record.failed.is_empty())
    }

    fn set_lines(
        &self,
        file: &Path,
        lines: Vec<LineBreakpoint>,
    ) -> Result<Vec<Breakpoint>, String> {
        let file = file.to_owned();
        self.call(SetBreakpoints { file, lines })
    }
}

impl Test<'_> {
    fn run(&mut self) -> Record {
        let mut record = Record::default();
        for (name, check) in CHECKS {
            let result = if name != "program" && self.connection.is_none() {
                Ok(Outcome::Skipped("there is no connection".into()))
            } else {
                check(self)
            };
            let (sign, text) = match &result {
                Ok(Outcome::Passed(text)) => ("passed ", text),
                Ok(Outcome::Skipped(text)) => ("skipped", text),
                Err(text) => ("FAILED ", text),
            };
            if !self.session.json {
                print_line(&format!("{sign}  {name:<12} {text}"));
            }
            let name = name.to_owned();
            match result {
                Ok(Outcome::Passed(_)) => record.passed.push(name),
                Ok(Outcome::Skipped(why)) => drop(record.skipped.insert(name, why)),
                Err(why) => drop(record.failed.insert(name, why)),
            }
        }
        record
    }

    fn wait(&self) -> Result<Stop, String> {
        match self.session.wait_for_stop(Some(STEP_TIME))? {
            State::Halted(stop) => Ok(stop),
            state => Err(format!("the chip is not halted but {state:?}")),
        }
    }

    /// The number of the exception that an Arm core handles. 0 is none.
    fn exception(&self) -> Result<Option<u32>, String> {
        let all = self.session.call(GetRegisters {})?;
        let status = all.iter().find(|one| one.name == "xpsr");
        Ok(status.map(|one| one.value & 0x1FF))
    }

    /// The engine knows the speed of some chips by itself. The core must be halted.
    fn knows_clock(&self) -> Result<bool, String> {
        match self.session.call(StartTiming {}) {
            Ok(_) => self.session.call(StopTiming {}).map(|_| true),
            Err(reason) if reason.contains("speed of the core is not known") => Ok(false),
            Err(reason) => Err(reason),
        }
    }

    /// Halts if it runs.
    fn halted(&self) -> Result<Stop, String> {
        match self.session.call(GetStatus {})?.state {
            State::Halted(stop) => Ok(stop),
            _ => match self.session.call(Pause {})? {
                State::Halted(stop) => Ok(stop),
                _ => self.wait(),
            },
        }
    }

    fn run_on(&self) -> Result<(), String> {
        self.session.forget_events();
        self.session.call(Run {})?;
        sleep(WHILE);
        match self.session.call(GetStatus {})?.state {
            State::Running => Ok(()),
            state => Err(format!("the program does not go on: {}", describe(&state))),
        }
    }

    fn read(&self, address: u32, length: u32) -> Result<Vec<u8>, String> {
        let address = format!("{address:#x}");
        let memory = self.session.call(ReadMemory { address, length })?;
        Ok(memory.data)
    }

    fn write(&self, address: u32, data: Vec<u8>) -> Result<(), String> {
        let address = format!("{address:#x}");
        self.session.call(WriteMemory { address, data })?;
        Ok(())
    }

    /// RAM that the program hardly ever uses, because it is far enough below the
    /// stack. Halts the program.
    fn below_stack(&self, length: u32) -> Result<Option<u32>, String> {
        self.halted()?;
        let stack = self.session.call(GetStackUse { quick: true })?;
        let Some(used) = stack.used else {
            return Ok(None);
        };
        let pointer = stack.top - used;
        let lowest = stack.limit.next_multiple_of(4);
        let address = (pointer.saturating_sub(1024) & !3).max(lowest);
        Ok((address + 4 * length <= pointer).then_some(address))
    }

    /// The program must run.
    fn find_changing(&self) -> Result<Option<Static>, String> {
        let mut statics = self.session.call(ListStatics {})?;
        statics.retain(|one| [1, 2, 4].contains(&one.size));
        statics.truncate(MOST_VARIABLES);
        let read = |one: &Static| self.read(one.address, one.size).ok();
        let before: Vec<_> = statics.iter().map(read).collect();
        sleep(WHILE);
        let mut pairs = statics.into_iter().zip(before);
        let found = pairs.find(|(one, before)| {
            let expression = one.name.clone();
            let has_number = || {
                let value = self.session.call(evaluate(expression));
                value.is_ok_and(|value| value.number.is_some())
            };
            // Some change for a moment only, and are nearly always the same.
            let changes_often = || {
                let look = |_| {
                    sleep(WHILE / 10);
                    read(one)
                };
                let values: Vec<_> = (0..6).map(look).collect();
                // A flag can have the same value at each look, by chance.
                values.iter().collect::<BTreeSet<_>>().len() > 2
            };
            before.is_some() && read(one) != *before && has_number() && changes_often()
        });
        Ok(found.map(|(one, _)| one))
    }
}

fn is_emulated(connection: Option<&Connection>) -> bool {
    connection.is_some_and(|one| one.probe.starts_with("emulator"))
}

fn evaluate(expression: String) -> Evaluate {
    Evaluate {
        expression,
        frame: 0,
        format: Format::Automatic,
    }
}

fn describe(state: &State) -> String {
    match state {
        State::Halted(stop) => format!("{:?} at {}", stop.reason, place(stop)),
        state => format!("{state:?}"),
    }
}

fn place(stop: &Stop) -> String {
    match &stop.function {
        Some(function) => function.clone(),
        None => format!("{:#010x}", stop.address),
    }
}

fn program(test: &mut Test) -> Result<Outcome, String> {
    let begin = Instant::now();
    test.session.forget_events();
    let status = test.session.call(Connect { program: true })?;
    let seconds = begin.elapsed().as_secs_f64();
    let connection = status.connection.ok_or("there is no connection")?;
    let text = format!(
        "{}, {} at {} kHz, {seconds:.1} s",
        connection.description, connection.core, connection.speed_khz
    );
    test.connection = Some(connection);
    let stop = match status.state {
        State::Halted(stop) => stop,
        _ => test.wait().map_err(|error| {
            format!("the program did not stop at its start, see `stop_at`: {error}")
        })?,
    };
    let text = format!("{text}, stopped in {}", place(&stop));
    test.code = test.read(stop.address & !3, 256)?;
    test.start = Some(stop);
    Ok(Outcome::Passed(text))
}

fn verify(test: &mut Test) -> Result<Outcome, String> {
    let comparison = test.session.call(CompareMemory {
        address: String::new(),
        file: None,
    })?;
    match comparison.differences.first() {
        Some(first) => Err(format!("the flash differs at {:#010x}", first.address)),
        None if comparison.compared == 0 => Err("nothing was compared".into()),
        None => Ok(Outcome::Passed(format!(
            "{} bytes in flash are right",
            comparison.compared
        ))),
    }
}

fn registers(test: &mut Test) -> Result<Outcome, String> {
    let stop = test.halted()?;
    let registers = test.session.call(GetRegisters {})?;
    match registers.iter().find(|register| register.name == "pc") {
        Some(pc) if pc.value == stop.address => {
            compare_floats(test, &registers, pc.value)?;
            Ok(Outcome::Passed(format!(
                "{} registers, pc {:#010x}",
                registers.len(),
                pc.value
            )))
        }
        Some(pc) => Err(format!(
            "pc is {:#010x}, but the program stands at {:#010x}",
            pc.value, stop.address
        )),
        None => Err("there is no pc".into()),
    }
}

/// Asks the core itself for its floating point registers. Libraries have their
/// own numbers for them, and a wrong one gives another register, not an error.
fn compare_floats(test: &Test, registers: &[RegisterValue], pc: u32) -> Result<(), String> {
    let floats = registers.iter().filter_map(|register| {
        let number = register.name.strip_prefix('s')?.parse::<u32>().ok()?;
        Some((register, number))
    });
    let ask = |number: u32| -> Result<u32, String> {
        test.write(0xE000_EDF4, number.to_le_bytes().into())?;
        let bytes = test.read(0xE000_EDF8, 4)?;
        let bytes = <[u8; 4]>::try_from(bytes).map_err(|_| "expected four bytes")?;
        Ok(u32::from_le_bytes(bytes))
    };
    // Only a Cortex-M can be asked, and the emulator does not answer.
    if !registers.iter().any(|one| one.name == "xpsr") || ask(15) != Ok(pc) {
        return Ok(());
    }
    for (register, number) in floats {
        let wanted = ask(0x40 + number)?;
        if register.value != wanted {
            return Err(format!(
                "{} is {wanted:#010x}, but {:#010x} was read",
                register.name, register.value
            ));
        }
    }
    Ok(())
}

/// Uses the free part of the stack, and puts back what was there.
fn memory(test: &mut Test) -> Result<Outcome, String> {
    test.halted()?;
    let registers = test.session.call(GetRegisters {})?;
    let is_stack = |name: &str| ["sp", "a1"].contains(&name);
    let pointer = registers.iter().find(|one| is_stack(&one.name));
    let pointer = pointer.ok_or("there is no stack pointer")?.value;
    // Not a multiple of four, to see whether the rest stays as it is.
    let (address, length) = ((pointer - 256) & !3, 64);
    let before = test.read(address, length)?;
    let pattern: Vec<u8> = (0..61).map(|n: u8| n.wrapping_mul(37) ^ 0x5A).collect();
    test.write(address + 1, pattern.clone())?;
    let after = test.read(address, length)?;
    test.write(address, before.clone())?;
    let mut wanted = before.clone();
    wanted[1..62].copy_from_slice(&pattern);
    if after != wanted {
        return Err(format!("RAM at {address:#010x} has not what was written"));
    }
    if test.read(address, length)? != before {
        return Err(format!("RAM at {address:#010x} was not put back"));
    }
    Ok(Outcome::Passed(format!(
        "wrote and read 61 bytes at {:#010x}",
        address + 1
    )))
}

fn step(test: &mut Test) -> Result<Outcome, String> {
    let before = test.halted()?;
    let mut stop = before.clone();
    for kind in [StepKind::Instruction, StepKind::Over] {
        test.session.forget_events();
        test.session.call(Step { kind })?;
        let next = test.wait()?;
        if next.reason != Reason::Step || next.address == stop.address {
            let state = State::Halted(next);
            return Err(format!(
                "{kind:?} ended wrong: {} after {:#010x}",
                describe(&state),
                stop.address
            ));
        }
        stop = next;
    }
    let line = |stop: &Stop| stop.location.as_ref().map_or(0, |place| place.line);
    Ok(Outcome::Passed(format!(
        "one instruction and one line, from line {} to {}. A step with all views took {} ms",
        line(&before),
        line(&stop),
        time_of_step(test)?.as_millis()
    )))
}

/// Until everything is there that the window shows after a step. The middle one
/// of a few.
fn time_of_step(test: &mut Test) -> Result<Duration, String> {
    let mut times = Vec::new();
    for _ in 0..7 {
        test.session.forget_events();
        let begin = Instant::now();
        let kind = StepKind::Instruction;
        test.session.call(Step { kind })?;
        test.wait()?;
        test.session.call(GetStack {})?;
        let (frame, format) = (0, Format::Automatic);
        test.session.call(GetLocals { frame, format })?;
        test.session.call(GetRegisters {})?;
        times.push(begin.elapsed());
    }
    times.sort();
    Ok(times[times.len() / 2])
}

fn stack(test: &mut Test) -> Result<Outcome, String> {
    test.halted()?;
    let frames = test.session.call(GetStack {})?;
    let names: Vec<_> = frames.iter().map(|frame| frame.function.as_str()).collect();
    if names.is_empty() {
        return Err("no function is active".into());
    }
    test.session.call(GetLocals {
        frame: 0,
        format: Format::Automatic,
    })?;
    Ok(Outcome::Passed(names.join(" < ")))
}

/// Starts the program again, which must come by the same place. A step must
/// also leave a place with a breakpoint.
fn breakpoint(test: &mut Test) -> Result<Outcome, String> {
    let place = test.start.as_ref().and_then(|stop| stop.location.clone());
    let Some(Location { file, line }) = place else {
        return Ok(Outcome::Skipped("the start has no line".into()));
    };
    let set = test.session.set_lines(&file, vec![line.into()])?;
    if !matches!(
        set.first().map(|one| &one.state),
        Some(BreakpointState::Ready { .. })
    ) {
        let states = set.iter().map(output::breakpoint);
        return Err(states.collect::<Vec<_>>().join(", "));
    }
    let result = test
        .session
        .call(Reset {
            halt: true,
            exact: false,
        })
        .and_then(|_| {
            test.session.forget_events();
            test.session.call(Run {})?;
            let stop = test.wait()?;
            test.session.forget_events();
            test.session.call(Step {
                kind: StepKind::Instruction,
            })?;
            Ok((stop, test.wait()?))
        });
    test.session.set_lines(&file, Vec::new())?;
    let (stop, next) = result?;
    let found = stop.location.as_ref().map(|place| place.line);
    if stop.reason != Reason::Breakpoint || found != Some(line) {
        let state = State::Halted(stop);
        return Err(format!("wanted line {line}, got {}", describe(&state)));
    }
    if next.address == stop.address {
        return Err(format!(
            "a step does not leave the breakpoint at {:#010x}",
            stop.address
        ));
    }
    Ok(Outcome::Passed(format!(
        "stopped at line {line}, and a step went on"
    )))
}

fn live(test: &mut Test) -> Result<Outcome, String> {
    test.run_on()?;
    test.changing = test.find_changing()?;
    let Some(variable) = &test.changing else {
        return Ok(Outcome::Skipped("no variable changes by itself".into()));
    };
    let watch = |expressions| SetWatch {
        expressions,
        rate: 1000,
        format: Format::Automatic,
    };
    test.session.forget_events();
    test.session.call(watch(vec![variable.name.clone()]))?;
    let begin = Instant::now();
    let mut values = Vec::new();
    let changes = |values: &[f64]| values.windows(2).any(|pair| pair[0] != pair[1]);
    // Long enough to measure the rate. With a slow probe or computer, it takes
    // longer until a change is seen.
    while begin.elapsed() < 2 * WHILE || !changes(&values) {
        let Some(event) = test.session.event(Some(begin + STEP_TIME))? else {
            break;
        };
        if let Event::Samples(samples) = event {
            values.extend(samples.points.iter().filter_map(|point| point.values[0]));
        }
    }
    let seconds = begin.elapsed().as_secs_f64();
    test.session.call(watch(Vec::new()))?;
    if !changes(&values) {
        return Err(format!(
            "{} does not change, seen {} times in {seconds:.0} s",
            variable.name,
            values.len()
        ));
    }
    let rate = values.len() as f64 / seconds;
    Ok(Outcome::Passed(format!(
        "{} {rate:.0} times per second",
        variable.name
    )))
}

/// Some chips stand still for each look at their memory. Then the program must
/// get its time in between.
fn live_pace(test: &mut Test) -> Result<Outcome, String> {
    const TICKS: &str = "xTickCount";
    let ticks = |test: &Test| -> Result<f64, String> {
        let value = test.session.call(evaluate(TICKS.into()))?;
        value.number.ok_or("the ticks are not a number".into())
    };
    if ticks(test).is_err() {
        return Ok(Outcome::Skipped(
            "only a program with FreeRTOS tells it".into(),
        ));
    }
    test.run_on()?;
    let pace = |test: &Test| -> Result<f64, String> {
        let (begin, first) = (Instant::now(), ticks(test)?);
        sleep(4 * WHILE);
        Ok((ticks(test)? - first) / begin.elapsed().as_secs_f64())
    };
    let alone = pace(test)?;
    let watch = |expressions| SetWatch {
        expressions,
        rate: 1000,
        format: Format::Automatic,
    };
    test.session.call(watch(vec![TICKS.into(); 3]))?;
    let watched = pace(test);
    test.session.call(watch(Vec::new()))?;
    let percent = watched? / alone * 100.0;
    if percent < 50.0 {
        return Err(format!(
            "with live values, the program has {percent:.0}% of its pace"
        ));
    }
    Ok(Outcome::Passed(format!(
        "{percent:.0}% of the pace of the program with three live values"
    )))
}

/// Some chips return wrong bytes while the program sleeps, without an error.
fn live_memory(test: &mut Test) -> Result<Outcome, String> {
    const LENGTH: u32 = 64;
    let Some(address) = test.below_stack(LENGTH)? else {
        return Ok(Outcome::Skipped(
            "the stack is nearly full or not known".into(),
        ));
    };
    let length = LENGTH;
    let before = test.read(address, length)?;
    let pattern: Vec<u8> = (0..64).map(|n: u8| n.wrapping_mul(91) ^ 0xC3).collect();
    test.write(address, pattern.clone())?;
    test.run_on()?;
    let mut wrong = 0;
    // Wrong words can be as rare as 1 in 3000.
    const READS: u32 = 1000;
    for _ in 0..READS {
        if test.read(address, length)? != pattern {
            wrong += 1;
        }
    }
    test.halted()?;
    test.write(address, before)?;
    if wrong > 0 {
        return Err(format!("{wrong} of {READS} reads were wrong"));
    }
    Ok(Outcome::Passed(format!("{READS} reads were right")))
}

fn watchpoint(test: &mut Test) -> Result<Outcome, String> {
    let Some(variable) = &test.changing else {
        return Ok(Outcome::Skipped("no variable changes by itself".into()));
    };
    test.halted()?;
    let watchpoint = Watchpoint {
        expression: variable.name.clone(),
        ..Watchpoint::default()
    };
    let set = test.session.call(SetWatchpoints {
        watchpoints: vec![watchpoint],
    })?;
    let result = match set.first().map(|one| &one.state) {
        Some(BreakpointState::Ready { .. }) => {
            test.session.forget_events();
            test.session.call(Run {}).and_then(|_| test.wait())
        }
        state => Err(format!("it was not set: {state:?}")),
    };
    test.session.call(SetWatchpoints {
        watchpoints: Vec::new(),
    })?;
    let stop = result?;
    if stop.reason != Reason::Watchpoint {
        return Err(format!("got {}", describe(&State::Halted(stop))));
    }
    test.busy = Some(stop.address);
    Ok(Outcome::Passed(format!(
        "{} in {}",
        stop.explanation.join(" "),
        place(&stop)
    )))
}

/// Code that runs all the time is often in the RAM, where a breakpoint takes the
/// place of an instruction. This one must run too when the program goes on. Not
/// each instruction shows it if it is left out, so this tries many lines.
fn busy_breakpoint(test: &mut Test) -> Result<Outcome, String> {
    const LINES: usize = 12;
    let Some(address) = test.busy else {
        return Ok(Outcome::Skipped("no code is known that runs often".into()));
    };
    test.halted()?;
    let place = format!("{address:#x}");
    let function = test.session.call(GetAssembly { place })?;
    let code = &function.instructions;
    // Those beside it run often too. Others can belong to the start.
    let mut near = code.clone();
    near.sort_by_key(|one| one.address.abs_diff(address));
    let mut stops: Vec<(Location, u32)> = Vec::new();
    for location in lines_of(&near).iter().take(LINES) {
        let Location { file, line } = location;
        test.session.set_lines(file, vec![(*line).into()])?;
        let result = stop_and_step(test, code);
        test.session.set_lines(file, Vec::new())?;
        if let Some(address) = result? {
            stops.push((location.clone(), address));
            test.busy_line.get_or_insert_with(|| location.clone());
        }
    }
    if stops.is_empty() {
        return Err(format!("never stopped in the function at {address:#010x}"));
    }
    let both = stop_at_neighbours(test, &stops)?;
    test.run_on()?;
    Ok(Outcome::Passed(format!(
        "at {} lines of {}, each with a step{}, and the program goes on",
        stops.len(),
        function.function.as_deref().unwrap_or("a function"),
        if both { ", and at two in one word" } else { "" }
    )))
}

/// Some cores compare whole words with the place of a breakpoint. Returns
/// whether two of these stops are in the same one.
fn stop_at_neighbours(test: &Test, stops: &[(Location, u32)]) -> Result<bool, String> {
    const STOPS: usize = 50;
    let mut pairs = stops.iter().enumerate().flat_map(|(index, one)| {
        let others = stops[index + 1..].iter();
        others.map(move |other| (one, other))
    });
    let is_near =
        |(one, other): &(&(_, u32), &(_, u32))| one.1 != other.1 && one.1 / 4 == other.1 / 4;
    let Some((one, other)) = pairs.find(is_near) else {
        return Ok(false);
    };
    let file = &one.0.file;
    let mut missing = vec![one.1, other.1];
    test.session
        .set_lines(file, vec![one.0.line.into(), other.0.line.into()])?;
    for _ in 0..STOPS {
        test.session.forget_events();
        test.session.call(Run {})?;
        let stop = test.wait()?;
        missing.retain(|address| *address != stop.address);
        if missing.is_empty() {
            break;
        }
    }
    test.session.set_lines(file, Vec::new())?;
    match missing.first() {
        None => Ok(true),
        Some(address) => Err(format!(
            "with breakpoints at {:#010x} and {:#010x}, it never stops at {address:#010x}",
            one.1, other.1
        )),
    }
}

/// More breakpoints in the flash than the core has units, which are then written
/// into the flash. They stop a program from its start on.
fn many_breakpoints(test: &mut Test) -> Result<Outcome, String> {
    const LINES: usize = 8;
    // One more than most of these chips have units.
    const ENOUGH: usize = 5;
    let core = test.connection.as_ref().map(|one| one.core.as_str());
    if core.is_none_or(|core| core.starts_with("Cortex")) {
        return Ok(Outcome::Skipped("only for ESP32 so far".into()));
    }
    let start = test.start.as_ref().and_then(|stop| stop.location.clone());
    let (Some(start), Some(stop)) = (start, &test.start) else {
        return Ok(Outcome::Skipped("the start has no line".into()));
    };
    let place = format!("{:#x}", stop.address);
    let code = test.session.call(GetAssembly { place })?.instructions;
    let mut lines: Vec<u32> = lines_of(&code).iter().map(|one| one.line).collect();
    lines.retain(|line| *line >= start.line);
    lines.sort_unstable();
    lines.truncate(LINES);
    if lines.len() < ENOUGH {
        return Ok(Outcome::Skipped("the start has too few lines".into()));
    }
    let (address, length) = (stop.address & !3, 512);
    test.halted()?;
    let program = test.read(address, length)?;
    test.session.call(Reset {
        halt: true,
        exact: false,
    })?;
    let wanted = lines.iter().map(|line| (*line).into()).collect();
    let set = test.session.set_lines(&start.file, wanted)?;
    let refused = set.iter().find_map(|one| match &one.state {
        BreakpointState::Ready { .. } => None,
        state => Some(format!("line {} was not set: {state:?}", one.line)),
    });
    let result = refused.map_or_else(|| stops_at_lines(test, lines.len()), Err);
    let shown = test.read(address, length);
    test.session.set_lines(&start.file, Vec::new())?;
    let stops = result?;
    if shown? != program {
        return Err("the memory does not show the program as it is without them".into());
    }
    if stops < ENOUGH {
        return Err(format!("stopped only at {stops} of {} lines", lines.len()));
    }
    test.run_on()?;
    test.halted()?;
    verify(test)?;
    Ok(Outcome::Passed(format!(
        "stopped at {stops} of {} lines, and the program goes on as it was before",
        lines.len()
    )))
}

/// At how many different lines the program stops one after the other.
fn stops_at_lines(test: &Test, count: usize) -> Result<usize, String> {
    let mut seen = BTreeSet::new();
    for _ in 0..count {
        test.session.forget_events();
        test.session.call(Run {})?;
        // The first one waits for the bootloader.
        let time = if seen.is_empty() { STEP_TIME } else { WHILE };
        let Ok(State::Halted(stop)) = test.session.wait_for_stop(Some(time)) else {
            break;
        };
        if stop.reason != Reason::Breakpoint {
            return Err(format!("got {}", describe(&State::Halted(stop))));
        }
        seen.extend(stop.location.map(|one| one.line));
    }
    test.halted()?;
    Ok(seen.len())
}

/// The lines of a function, without those that come from other files.
fn lines_of(code: &[Instruction]) -> Vec<Location> {
    let mut lines: Vec<Location> = Vec::new();
    for location in code.iter().filter_map(|one| one.location.clone()) {
        let is_same = |one: &Location| one.file == location.file;
        if lines.first().is_none_or(is_same) && !lines.contains(&location) {
            lines.push(location);
        }
    }
    lines
}

/// Whether the program came to the breakpoint. A step from there must lead where
/// the instruction leads.
fn stop_and_step(test: &Test, code: &[Instruction]) -> Result<Option<u32>, String> {
    test.session.forget_events();
    test.session.call(Run {})?;
    let Ok(State::Halted(stop)) = test.session.wait_for_stop(Some(WHILE)) else {
        // This line runs only now and then.
        test.halted()?;
        return Ok(None);
    };
    let address = stop.address;
    if stop.reason != Reason::Breakpoint {
        return Err(format!("got {}", describe(&State::Halted(stop))));
    }
    test.session.forget_events();
    test.session.call(Step {
        kind: StepKind::Instruction,
    })?;
    let next = test.wait()?.address;
    let ways = ways_on(code, address);
    if !ways.is_empty() && !ways.contains(&next) {
        return Err(format!(
            "a step from {address:#010x} leads to {next:#010x} and not to {:#010x}",
            ways[0]
        ));
    }
    Ok(Some(address))
}

/// The addresses that can follow, or none if only the registers tell.
fn ways_on(code: &[Instruction], address: u32) -> Vec<u32> {
    let mut rest = code.iter().skip_while(|one| one.address != address);
    let Some(Instruction { name, target, .. }) = rest.next() else {
        return Vec::new();
    };
    const AWAY: [&str; 17] = [
        "b", "b.n", "b.w", "bl", "blx", "bx", "pop", "j", "jx", "jr", "jal", "jalr", "ret",
        "ret.n", "retw", "retw.n", "cret",
    ];
    let goes_away = AWAY.contains(&name.as_str()) || name.starts_with("call");
    let after = rest.next().map(|one| one.address);
    let after = after.filter(|_| !goes_away);
    target.iter().copied().chain(after).collect()
}

/// Each halt leaves an interrupt waiting, if the program has a timer. A step must
/// not enter it.
fn halt(test: &mut Test) -> Result<Outcome, String> {
    for _ in 0..5 {
        test.run_on()?;
        let begin = Instant::now();
        test.session.call(Pause {})?;
        test.halted()?;
        if begin.elapsed() > 2 * WHILE {
            return Err(format!("needed {:.1} s", begin.elapsed().as_secs_f64()));
        }
        // More than the time until the next interrupt.
        std::thread::sleep(Duration::from_millis(5));
        let before = test.exception()?;
        test.session.call(Step {
            kind: StepKind::Instruction,
        })?;
        test.halted()?;
        if before == Some(0) && test.exception()? != Some(0) {
            return Err("a step entered an interrupt".into());
        }
    }
    Ok(Outcome::Passed("five times, each with a step".into()))
}

/// Both cores halt together, each one can be looked at and makes its own steps,
/// and a line where only the second one comes by stops both.
fn cores(test: &mut Test) -> Result<Outcome, String> {
    if test.connection.as_ref().is_none_or(|one| one.cores < 2) {
        return Ok(Outcome::Skipped("only one core is debugged".into()));
    }
    test.halted()?;
    let list = test.session.call(GetCores {})?;
    if !list.are_used() {
        return Ok(Outcome::Skipped("the program uses only one core".into()));
    }
    let places = |list: &Cores| list.cores.iter().map(|one| one.address).collect::<Vec<_>>();
    if places(&test.session.call(GetCores {})?) != places(&list) {
        return Err("a core moves although the program is halted".into());
    }
    for core in &list.cores {
        let index = core.index;
        test.session.call(SelectCore { index })?;
        if test.session.call(GetStack {})?.is_empty() {
            return Err(format!("core {index} has no functions"));
        }
        let before = places(&test.session.call(GetCores {})?);
        test.session.forget_events();
        test.session.call(Step {
            kind: StepKind::Instruction,
        })?;
        test.halted()?;
        let after = places(&test.session.call(GetCores {})?);
        for other in list.cores.iter().map(|one| one.index as usize) {
            if other != index as usize && after[other] != before[other] {
                return Err(format!("a step of core {index} moved core {other}"));
            }
        }
    }
    let other = list
        .cores
        .iter()
        .find(|core| core.index > 0 && core.is_used);
    let Some((core, place)) = other.and_then(|core| Some((core, core.location.clone()?))) else {
        return Err("the second core stands at no line".into());
    };
    test.session
        .set_lines(&place.file, vec![place.line.into()])?;
    let stops = (0..5).map(|_| {
        test.session.forget_events();
        test.session.call(Run {})?;
        let stop = test.wait()?;
        test.session.call(GetCores {})?;
        Ok(stop.core == Some(core.index) && stop.reason == Reason::Breakpoint)
    });
    let stops = stops.collect::<Result<Vec<bool>, String>>();
    test.session.set_lines(&place.file, Vec::new())?;
    if stops?.contains(&false) {
        return Err(format!("something else stopped core {}", core.index));
    }
    test.run_on()?;
    Ok(Outcome::Passed(
        "each one steps alone, and five breakpoints of the second core stopped both".into(),
    ))
}

fn threads(test: &mut Test) -> Result<Outcome, String> {
    let system = test.connection.as_ref().and_then(|one| one.system.clone());
    let Some(system) = system else {
        return Ok(Outcome::Skipped("the program has no threads".into()));
    };
    test.halted()?;
    let list = test.session.call(GetThreads {})?;
    if list.threads.is_empty() {
        return Err(format!("{system} has no threads"));
    }
    for thread in &list.threads {
        // The probe shows one core, and this thread can run on the other one.
        let is_elsewhere = thread.state == ThreadState::Running
            && thread.stack.is_some_and(|stack| stack.used.is_none());
        if is_elsewhere {
            continue;
        }
        test.session.call(SelectThread {
            id: Some(thread.id),
        })?;
        if test.session.call(GetStack {})?.is_empty() {
            return Err(format!("{} has no functions", thread.name));
        }
        if let Some(stack) = thread.stack
            && let (Some(needed), Some(highest)) = (stack.needed, stack.highest)
            && highest > needed
            && !stack.needs_more
        {
            return Err(format!(
                "{} has used {highest} bytes of its stack, but its code can need only {needed}",
                thread.name
            ));
        }
    }
    test.session.call(SelectThread { id: None })?;
    let names = list.threads.iter().map(|one| one.name.as_str());
    let names: Vec<_> = names.collect();
    let objects = test.session.call(GetObjects {})?.objects.len();
    Ok(Outcome::Passed(format!(
        "{system}: {}, {objects} queues, semaphores and the like",
        names.join(", ")
    )))
}

/// Only reads them. A test must never change the option bytes of a board.
fn options(test: &mut Test) -> Result<Outcome, String> {
    let is_stm32 = test.connection.as_ref().is_some_and(|connection| {
        let device = connection.device.as_deref();
        device.is_some_and(|name| name.starts_with("STM32"))
    });
    if !is_stm32 {
        return Ok(Outcome::Skipped("only real STM32 chips have them".into()));
    }
    if tools::option_byte_files().is_empty() {
        return Ok(Outcome::Skipped("STM32CubeProgrammer is missing".into()));
    }
    let first = test.session.call(GetOptionBytes {})?;
    if first != test.session.call(GetOptionBytes {})? {
        return Err("they were different when read again".into());
    }
    let mut all = first.groups.iter().flat_map(|group| &group.options);
    let count = all.clone().count();
    // Newer families have the state of the product in its place.
    let names = ["RDP", "RDP_level", "PRODUCT_STATE"];
    let protection = all.find(|option| names.contains(&option.name.as_str()));
    let protection = protection.ok_or("the read protection is missing")?;
    Ok(Outcome::Passed(format!(
        "{count} read, {} {} {}",
        protection.name,
        protection.hex(),
        protection.explained()
    )))
}

fn peripherals(test: &mut Test) -> Result<Outcome, String> {
    let list = match test.session.call(ListPeripherals {}) {
        Ok(list) if !list.is_empty() => list,
        Ok(_) => return Ok(Outcome::Skipped("there is no description".into())),
        Err(why) => return Ok(Outcome::Skipped(why)),
    };
    test.halted()?;
    let mut problem = String::new();
    for peripheral in &list {
        let path = peripheral.name.clone();
        match test.session.call(ReadPeripheral { path }) {
            Ok(values) if values.iter().any(|one| one.value.is_some()) => {
                return Ok(Outcome::Passed(format!(
                    "{} known, read {}",
                    list.len(),
                    peripheral.name
                )));
            }
            Ok(_) => {}
            Err(error) => problem = error,
        }
    }
    Err(format!("none can be read. {problem}"))
}

fn swo(test: &mut Test) -> Result<Outcome, String> {
    if !test.connection.as_ref().is_some_and(|one| one.swo) {
        return Ok(Outcome::Skipped("not with this chip and probe".into()));
    }
    test.halted()?;
    if !test.knows_clock()? {
        return Ok(Outcome::Skipped(NO_CLOCK.into()));
    }
    test.session.call(StartTiming {})?;
    let ran = test.run_on();
    test.session.call(StopTiming {})?;
    ran?;
    let timing = test.session.call(GetTiming {})?;
    if timing.samples == 0 {
        return Err("nothing was received. Is SWO of the chip connected to the probe?".into());
    }
    Ok(Outcome::Passed(format!(
        "{} samples, {} interrupts, core at {} MHz, lost {}",
        timing.samples,
        timing.interrupts.len(),
        f64::from(timing.core_clock_hz) / 1e6,
        timing.lost
    )))
}

/// Records who writes a variable that changes by itself.
fn accesses(test: &mut Test) -> Result<Outcome, String> {
    if !test.connection.as_ref().is_some_and(|one| one.swo) {
        return Ok(Outcome::Skipped("not with this chip and probe".into()));
    }
    let Some(name) = test.changing.as_ref().map(|one| one.name.clone()) else {
        return Ok(Outcome::Skipped("no variable changes by itself".into()));
    };
    test.halted()?;
    let started = test.session.call(StartAccesses {
        expressions: vec![name.clone()],
        access: Access::Write,
    });
    match started {
        Err(reason) if reason.starts_with("not supported") => {
            return Ok(Outcome::Skipped("not with this core so far".into()));
        }
        other => other?,
    };
    let ran = test.run_on();
    test.session.call(StopTiming {})?;
    ran?;
    let log = test.session.call(GetAccesses { most: 1000 })?;
    let Some(last) = log.entries.last() else {
        return Err(format!("no access to {name} was received"));
    };
    if log.entries.iter().all(|entry| entry.function.is_none()) {
        return Err("the instructions are not in the program".into());
    }
    let writes: u32 = log.variables.iter().map(|one| one.writes).sum();
    let function = last.function.as_deref().unwrap_or("unknown code");
    Ok(Outcome::Passed(format!(
        "{writes} writes of {name}, the last one by {function}, {} gaps",
        log.lost
    )))
}

/// Goes from one kind of recording to another while the program runs. Each of
/// them must bring something.
fn timeline(test: &mut Test) -> Result<Outcome, String> {
    const ROUNDS: u32 = 20;
    /// For each 100 events.
    const MOST_LOST: u32 = 5;
    if !test.connection.as_ref().is_some_and(|one| one.swo) {
        return Ok(Outcome::Skipped("not with this chip and probe".into()));
    }
    test.halted()?;
    if !test.knows_clock()? {
        return Ok(Outcome::Skipped(NO_CLOCK.into()));
    }
    let (mut empty, mut events, mut lost, mut worst) = (0, 0, 0, 0);
    // Events and seconds, as `timing` and as the timeline tell them.
    let mut exact = (0, 0.0);
    let mut shown = 0.0;
    let mut has_steps = false;
    let mut slowest = Duration::ZERO;
    let count = |timeline: &Timeline| timeline.lanes.iter().map(|lane| lane.count).sum::<u32>();
    for _ in 0..ROUNDS {
        // SysTick stands still in a halt, and other timers do not. So the
        // interrupts meet in some of the rounds.
        test.halted()?;
        test.session.call(Run {})?;
        test.session.call(StartTiming {})?;
        let (timing, time) = received(
            || test.session.call(GetTiming {}),
            |timing| timing.samples > 0,
        )?;
        slowest = slowest.max(time);
        test.session.call(StartTimeline {
            expressions: Vec::new(),
        })?;
        let get = || {
            test.session.call(GetTimeline {
                end: None,
                seconds: 1.0,
                parts: 0,
            })
        };
        // The program can be without interrupts, but time passes always.
        let is_quiet = timing.interrupts.is_empty();
        let (timeline, time) = received(get, |timeline| is_quiet || count(timeline) > 0)?;
        slowest = slowest.max(time);
        if timing.samples == 0 || (count(&timeline) == 0 && !is_quiet) {
            empty += 1;
        }
        let here = count(&timeline);
        events += here;
        shown += timeline.end - timeline.start;
        exact.0 += timing.interrupts.iter().map(|one| one.count).sum::<u32>();
        exact.1 += timing.seconds;
        has_steps |= timeline.step * f64::from(timing.core_clock_hz) > 1.5;
        lost += timeline.lost;
        worst = worst.max(100 * timeline.lost / here.max(1));
    }
    test.session.call(StopTiming {})?;
    if empty > 0 {
        return Err(format!("{empty} of {ROUNDS} times nothing was received"));
    }
    // A wrong unit of the time makes a difference of at least 4 times.
    let speeds = (f64::from(exact.0) / exact.1, f64::from(events) / shown);
    if exact.0 > 0 && !(0.5..2.0).contains(&(speeds.1 / speeds.0)) {
        return Err(format!(
            "the time is wrong: {:.0} events per second, and {:.0} as `timing` tells",
            speeds.1, speeds.0
        ));
    }
    // A core that tells the time of each cycle has no room for them.
    if has_steps && worst > MOST_LOST {
        return Err(format!(
            "interrupts that come together are missing: {lost} gaps with {events} events, and \
             {worst} for each 100 in one round"
        ));
    }
    let slowest = slowest.as_millis();
    let (measured, told) = speeds;
    Ok(Outcome::Passed(format!(
        "{events} events, {lost} gaps, {told:.0} per second and {measured:.0} with `timing`, the \
         first within {slowest} ms"
    )))
}

/// Asks until something has arrived, and tells how long that took. A computer
/// that is busy with other work gets it later, but complete.
fn received<T>(
    get: impl Fn() -> Result<T, String>,
    has_data: impl Fn(&T) -> bool,
) -> Result<(T, Duration), String> {
    const EACH: Duration = Duration::from_millis(100);
    const PATIENCE: Duration = Duration::from_secs(1);
    let start = Instant::now();
    loop {
        sleep(EACH);
        let answer = get()?;
        let time = start.elapsed();
        if has_data(&answer) || time >= PATIENCE {
            return Ok((answer, time));
        }
    }
}

/// Breakpoints must also work after the program has restarted the chip: one at
/// its start, and one in code that may be in the RAM, which the restart loads
/// again.
fn restart(test: &mut Test) -> Result<Outcome, String> {
    let core = test.connection.as_ref().map(|one| one.core.as_str());
    let start = test.start.as_ref().and_then(|stop| stop.location.clone());
    let (Some(start), Some(core)) = (start, core) else {
        return Ok(Outcome::Skipped("the start has no line".into()));
    };
    if core.starts_with("Cortex") {
        return Ok(Outcome::Skipped("only for ESP32 so far".into()));
    }
    let has_few_units = core.starts_with("RISC-V");
    let code = |place: &str| {
        let place = place.into();
        test.session.call(GetAssembly { place })
    };
    // The second one lets no interrupt run any more, so what stops then has
    // stopped after the restart.
    let (all, last) = (code("esp_restart")?, code("esp_restart_noos")?);
    let (Some(begin), Some(end)) = (all.instructions.first(), last.instructions.first()) else {
        return Ok(Outcome::Skipped("the program has no `esp_restart`".into()));
    };
    let mut places = vec![restart_until(test, begin.address, &start)?];
    if let Some(busy) = test.busy_line.clone() {
        // Three that are never reached take the units of the core, so the one in
        // the RAM changes the program, which a restart loads again. The first
        // line has the same place as the second.
        let count = if has_few_units { 3 } else { 0 };
        let unused = lines_of(&all.instructions);
        let unused: Vec<_> = unused.into_iter().skip(1).take(count).collect();
        if let Some(Location { file, .. }) = unused.first() {
            let lines = unused.iter().map(|one| one.line.into()).collect();
            test.session.set_lines(file, lines)?;
        }
        // Once can be luck: it depended on where the core was.
        let again = (0..5).map(|_| restart_until(test, end.address, &busy));
        let result = again.collect::<Result<Vec<_>, _>>();
        if let Some(Location { file, .. }) = unused.first() {
            test.session.set_lines(file, Vec::new())?;
        }
        places.extend(result?.pop());
    }
    Ok(Outcome::Passed(format!(
        "stopped in {} again",
        places.join(" and ")
    )))
}

fn restart_until(test: &Test, restart: u32, location: &Location) -> Result<String, String> {
    let Location { file, line } = location;
    test.halted()?;
    test.session.call(Assign {
        expression: "$pc".into(),
        value: format!("{restart:#x}"),
        frame: 0,
    })?;
    test.session.set_lines(file, vec![(*line).into()])?;
    test.session.forget_events();
    let result = test.session.call(Run {}).and_then(|_| test.wait());
    test.session.set_lines(file, Vec::new())?;
    let stop = result?;
    if stop.reason != Reason::Breakpoint {
        return Err(format!("got {}", describe(&State::Halted(stop))));
    }
    Ok(place(&stop))
}

/// Lets the program run where no code is, and then write where nothing is. It is
/// broken after that, until the next check resets it.
fn fault(test: &mut Test) -> Result<Outcome, String> {
    // Writing the flash can switch off what stops the core at a crash.
    test.session.call(Disconnect {})?;
    program(test)?;
    test.halted()?;
    test.session.call(Assign {
        expression: "$pc".into(),
        value: "0xF0000000".into(),
        frame: 0,
    })?;
    test.session.forget_events();
    test.session.call(Run {})?;
    let stop = test.wait()?;
    if stop.reason != Reason::Fault {
        return Err(format!("got {}", describe(&State::Halted(stop))));
    }
    if stop.explanation.is_empty() {
        return Err("the reason was not found".into());
    }
    let mut told = stop.explanation;
    told.extend(wrong_write(test)?);
    Ok(Outcome::Passed(told.join(", ")))
}

/// The programs of `firmware/boards` write to a wrong address when this variable
/// is set. The stop must name their line and not the handler, and the exact one
/// where the core can find it.
fn wrong_write(test: &mut Test) -> Result<Option<String>, String> {
    const WISH: &str = "crash_now";
    /// The functions that do nothing else.
    const CULPRITS: [&str; 2] = ["crash", "write_to"];
    if !test.has(WISH)? {
        return Ok(None);
    }
    let crash = |exact: bool| {
        test.session.call(Reset { halt: true, exact })?;
        // The start of the program clears the variable.
        test.run_on()?;
        test.halted()?;
        test.session.call(Assign {
            expression: WISH.into(),
            value: "1".into(),
            frame: 0,
        })?;
        test.session.forget_events();
        test.session.call(Run {})?;
        let stop = test.wait()?;
        let at = place(&stop);
        if stop.reason != Reason::Fault || stop.explanation.is_empty() {
            return Err(format!("a wrong write did not explain itself at {at}"));
        }
        let stack = test.session.call(GetStack {})?;
        let shown = stack.get(stop.frame).map(|one| &one.function);
        if shown != stop.function.as_ref() {
            return Err(format!("{at} is not function {} of the stack", stop.frame));
        }
        let file = stop.location.as_ref().map(|one| one.file.as_path());
        if !file.is_some_and(|file| file.ends_with("main.c")) {
            return Err(format!("a wrong write led to {at}, not to its function"));
        }
        let culprit = stop.function.as_deref().unwrap_or_default();
        Ok((CULPRITS.contains(&culprit), at, stop))
    };
    let (is_exact, first, stop) = crash(false)?;
    if is_exact {
        return Ok(Some(format!("exactly {first}")));
    }
    if !stop.inexact {
        // Such as a Cortex-M7, which has no way to find it.
        let is_told = stop.explanation.iter().any(|why| why.contains("earlier"));
        let told = is_told.then(|| Some(format!("after the line, {first}")));
        return told.ok_or_else(|| format!("{first} was called the line of a wrong write"));
    }
    match crash(true)? {
        (true, exact, stop) if !stop.inexact => Ok(Some(format!("exactly {exact}, not {first}"))),
        (_, at, _) => Err(format!(
            "without the write buffer the crash is still at {at}"
        )),
    }
}

fn reset(test: &mut Test) -> Result<Outcome, String> {
    test.session.call(Reset {
        halt: true,
        exact: false,
    })?;
    let stop = test.halted()?;
    test.run_on()?;
    Ok(Outcome::Passed(format!("halted in {}", place(&stop))))
}

/// A bootloader copies a part of the program to the RAM, and a breakpoint there
/// can be set only afterwards. The first line of the program shows whether that
/// is in time, because it never runs again.
fn start_breakpoint(test: &mut Test) -> Result<Outcome, String> {
    const ROUNDS: u32 = 5;
    let place = "call_start_cpu0".to_owned();
    let Ok(code) = test.session.call(GetAssembly { place }) else {
        return Ok(Outcome::Skipped("only for ESP32 so far".into()));
    };
    let first = code.instructions.first();
    let Some(Location { file, line }) = first.and_then(|one| one.location.clone()) else {
        let why = "the start of the program has no line";
        return Ok(Outcome::Skipped(why.into()));
    };
    let set = test.session.set_lines(&file, vec![line.into()])?;
    // The first line with a statement can be a later one.
    let Some(&BreakpointState::Ready { line }) = set.first().map(|one| &one.state) else {
        let states = set.iter().map(output::breakpoint);
        return Err(states.collect::<Vec<_>>().join(", "));
    };
    let mut stops = 0;
    let result = (0..ROUNDS).try_for_each(|_| {
        test.session.call(Reset {
            halt: true,
            exact: false,
        })?;
        test.session.forget_events();
        test.session.call(Run {})?;
        if let State::Halted(stop) = test.session.wait_for_stop(Some(STEP_TIME))? {
            let found = stop.location.as_ref().map(|place| place.line);
            stops += u32::from(stop.reason == Reason::Breakpoint && found == Some(line));
        }
        Ok::<_, String>(())
    });
    test.session.set_lines(&file, Vec::new())?;
    result?;
    test.run_on()?;
    if stops < ROUNDS {
        return Err(format!(
            "stopped at the first line of the program in {stops} of {ROUNDS} starts"
        ));
    }
    Ok(Outcome::Passed(format!(
        "stopped at the first line of the program, line {line}, in {stops} starts"
    )))
}

/// While a program starts, it can switch its flash off for a moment. A read then
/// has wrong bytes, and can crash the program.
fn start_memory(test: &mut Test) -> Result<Outcome, String> {
    const ROUNDS: u32 = 20;
    if is_emulated(test.connection.as_ref()) {
        return Ok(Outcome::Skipped("an emulated chip never does that".into()));
    }
    let Some(start) = &test.start else {
        return Ok(Outcome::Skipped("the program did not start".into()));
    };
    let (address, length) = (start.address & !3, test.code.len() as u32);
    let (mut reads, mut wrong, mut crashes) = (0, 0, 0);
    for _ in 0..ROUNDS {
        test.session.call(Reset {
            halt: false,
            exact: false,
        })?;
        let begin = Instant::now();
        while begin.elapsed() < WHILE {
            reads += 1;
            if test.read(address, length)? != test.code {
                wrong += 1;
            }
        }
        if test.session.call(GetStatus {})?.state != State::Running {
            crashes += 1;
        }
    }
    if wrong + crashes > 0 {
        return Err(format!(
            "{wrong} of {reads} reads were wrong, and the program crashed in {crashes} of {ROUNDS} starts"
        ));
    }
    Ok(Outcome::Passed(format!("{reads} reads were right")))
}

/// Leaves the running program alone, and comes back to it. A halted program
/// goes on when the debugger leaves.
fn attach(test: &mut Test) -> Result<Outcome, String> {
    if is_emulated(test.connection.as_ref()) {
        return Ok(Outcome::Skipped("an emulated chip ends with it".into()));
    }
    let (file, lines) = passed_lines(test)?;
    for (halts, what) in [(false, "a running"), (true, "a halted")] {
        test.session.set_lines(&file, lines.clone())?;
        if halts {
            test.halted()?;
        }
        test.session.call(Disconnect {})?;
        test.session.set_lines(&file, Vec::new())?;
        test.session.forget_events();
        let status = test.session.call(Connect { program: false })?;
        if status.state != State::Running {
            let state = describe(&status.state);
            return Err(format!(
                "after leaving {what} program, it does not run: {state}"
            ));
        }
        // Nothing of the debugger may stay in the program.
        verify(test).map_err(|error| format!("after leaving {what} program, {error}"))?;
        if test.session.told("another program") {
            return Err("it took its own program for another one".into());
        }
    }
    // A second core reads the flash while the first one starts and switches it
    // off. That must not stay in a cache. A connection that wrote the program
    // does not show it, because SEGGER's library answers from what it wrote.
    test.session.call(Reset {
        halt: true,
        exact: false,
    })?;
    test.halted()?;
    test.run_on()?;
    verify(test).map_err(|error| format!("after a restart, {error}"))?;
    test.session.call(Disconnect {})?;
    Ok(Outcome::Passed(format!(
        "the program was not disturbed, also with {} breakpoints in place",
        lines.len()
    )))
}

/// Without a project nobody knows the chip, and its program can sleep nearly all
/// the time. Nothing of the debugger is there to keep it awake.
fn find_target(test: &mut Test) -> Result<Outcome, String> {
    const ROUNDS: u32 = 5;
    let Some(connection) = &test.connection else {
        return Ok(Outcome::Skipped("the chip is not known".into()));
    };
    let is_arm = connection.core.starts_with("Cortex");
    if is_emulated(Some(connection)) || connection.probe.starts_with("jlink:") && !is_arm {
        return Ok(Outcome::Skipped("not with this chip and probe".into()));
    }
    let mut name = String::new();
    for round in 1..=ROUNDS {
        let found = client::find_targets()?;
        let own = found.iter().find(|one| one.probe == connection.probe);
        let own = own.ok_or("the probe is not among those that were found")?;
        if own.probe_name.starts_with("ESP-Prog") {
            return Ok(Outcome::Skipped("this probe does not tell it".into()));
        }
        if !own.is_known() {
            return Err(format!("round {round} of {ROUNDS}: {}", own.problem));
        }
        name = own.name().to_owned();
    }
    Ok(Outcome::Passed(format!("{name}, {ROUNDS} times")))
}

/// Lines at the start of the program which do not come again, with breakpoints.
fn passed_lines(test: &Test) -> Result<(PathBuf, Vec<LineBreakpoint>), String> {
    const MOST: usize = 8;
    let start = test.start.as_ref();
    let Some((stop, location)) = start.and_then(|one| Some((one, one.location.clone()?))) else {
        return Ok((PathBuf::new(), Vec::new()));
    };
    let place = format!("{:#x}", stop.address);
    let code = test.session.call(GetAssembly { place })?.instructions;
    let free = test.session.call(GetSlots {})?;
    let free = free.map_or(MOST, |slots| slots.lines.saturating_sub(slots.lines_used));
    let mut lines: Vec<u32> = lines_of(&code).iter().map(|one| one.line).collect();
    lines.truncate(free.min(MOST));
    let rules = |lines: &[u32]| lines.iter().map(|line| (*line).into()).collect::<Vec<_>>();
    loop {
        test.halted()?;
        test.session.set_lines(&location.file, rules(&lines))?;
        test.session.forget_events();
        test.session.call(Run {})?;
        let Ok(State::Halted(stop)) = test.session.wait_for_stop(Some(WHILE)) else {
            return Ok((location.file, rules(&lines)));
        };
        let again = stop.location.map(|one| one.line);
        let before = lines.len();
        lines.retain(|line| Some(*line) != again);
        if lines.len() == before {
            return Err(format!("got {:?} at {again:?}", stop.reason));
        }
    }
}

/// Without a debugger, the control lines of the port reset the chip. Windows
/// needs more than the others to send them.
fn serial_reset(test: &mut Test) -> Result<Outcome, String> {
    let probe = test.connection.as_ref().map(|one| one.probe.as_str());
    if !probe.is_some_and(|probe| probe.starts_with("esp:")) {
        return Ok(Outcome::Skipped("only for the USB port of an ESP32".into()));
    }
    const ROUNDS: u32 = 5;
    for round in 1..=ROUNDS {
        // Right after the last one was closed, which must not be in the way.
        test.session.call(OpenSerial {
            port: String::new(),
            baud: None,
            format: None,
            reset: false,
        })?;
        // The chip keeps some text that nobody has read.
        sleep(WHILE);
        test.session.forget_events();
        test.session.call(ResetSerial {})?;
        let end = Instant::now() + STEP_TIME;
        let mut text = String::new();
        // The first line of the chip after each reset.
        while !text.contains("rst:") {
            match test.session.event(Some(end))? {
                Some(Event::Received(output)) => text.push_str(&output.text),
                Some(_) => {}
                None => {
                    test.session.call(CloseSerial {})?;
                    return Err(format!("nothing tells of reset {round}"));
                }
            }
        }
        test.session.call(CloseSerial {})?;
    }
    Ok(Outcome::Passed(format!("{ROUNDS} resets were seen")))
}

/// Trace that stays on without a listener blocks every program that writes to
/// it, and a reset of the chip does not end it.
fn swo_left(test: &mut Test) -> Result<Outcome, String> {
    const CONTROL: u32 = 0xE000_0E80;
    const PORTS: u32 = 0xE000_0E00;
    if !test.connection.as_ref().is_some_and(|one| one.swo) {
        return Ok(Outcome::Skipped("not with this chip and probe".into()));
    }
    let connect = |test: &mut Test| {
        test.session.call(Disconnect {})?;
        test.session.call(Connect { program: false })?;
        Ok::<_, String>(test.read(CONTROL, 1)?[0] & 1 != 0)
    };
    test.halted()?;
    if !test.knows_clock()? {
        return Ok(Outcome::Skipped(NO_CLOCK.into()));
    }
    test.session.call(StartTiming {})?;
    let control = test.read(CONTROL, 4)?;
    if connect(test)? {
        return Err("it stays on after the end of the connection".into());
    }
    // As after an engine that could not end in order.
    test.write(PORTS, vec![0xFF; 4])?;
    test.write(CONTROL, control)?;
    if connect(test)? {
        return Err("it stays on after a debugger that ended without order".into());
    }
    Ok(Outcome::Passed("it is off after each connection".into()))
}

/// A chip can switch its bus off as soon as the program sleeps. Reads just
/// after attaching must not be the ones that find it out.
fn attach_memory(test: &mut Test) -> Result<Outcome, String> {
    const ROUNDS: u32 = 20;
    const READS: u32 = 20;
    if is_emulated(test.connection.as_ref()) {
        return Ok(Outcome::Skipped("an emulated chip ends with it".into()));
    }
    let Some(start) = &test.start else {
        return Ok(Outcome::Skipped("the program did not start".into()));
    };
    let (address, length) = (start.address & !3, test.code.len() as u32);
    let begin = Instant::now();
    let (mut rounds, mut wrong) = (0, 0);
    while rounds < ROUNDS && begin.elapsed() < STEP_TIME {
        // This also puts the clocks back that the debugger has changed.
        test.session.call(Reset {
            halt: true,
            exact: false,
        })?;
        test.session.call(Disconnect {})?;
        test.session.call(Connect { program: false })?;
        for _ in 0..READS {
            if test.read(address, length)? != test.code {
                wrong += 1;
            }
        }
        rounds += 1;
    }
    let reads = rounds * READS;
    if wrong > 0 {
        return Err(format!("{wrong} of {reads} reads were wrong"));
    }
    Ok(Outcome::Passed(format!("{reads} reads were right")))
}

fn check_setup(target: &Target) -> Result<(), String> {
    let file = target.file.display();
    let text = fs::read_to_string(&target.file).map_err(|error| format!("{file}: {error}"))?;
    let table: toml::Table = toml::from_str(&text).map_err(|error| format!("{file}: {error}"))?;
    let setups = table.get("setup").and_then(|setups| setups.as_array());
    let ids = setups.into_iter().flatten();
    let ids: Vec<_> = ids.filter_map(|one| one.get("id")?.as_str()).collect();
    if ids.contains(&target.setup.as_str()) {
        return Ok(());
    }
    Err(format!(
        "{file} has no setup `{}`. It has {}",
        target.setup,
        ids.join(", ")
    ))
}

fn append(file: &Path, record: &Record) -> Result<(), String> {
    let problem = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    let mut text = fs::read_to_string(file).map_err(|error| problem(&error))?;
    let entry = toml::to_string(&BTreeMap::from([("result", [record])]));
    text.push('\n');
    text.push_str(&entry.map_err(|error| problem(&error))?);
    fs::write(file, text).map_err(|error| problem(&error))
}

/// Year, month and day in UTC.
fn today() -> String {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    date(now.map_or(0, |time| time.as_secs() / 86400))
}

fn date(mut days: u64) -> String {
    let is_leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let mut year = 1970;
    loop {
        let length = if is_leap(year) { 366 } else { 365 };
        if days < length {
            break;
        }
        days -= length;
        year += 1;
    }
    let february = if is_leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!("{year}-{month:02}-{:02}", days + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_date() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(19_782), "2024-02-29");
        assert_eq!(date(20_819), "2027-01-01");
    }

    #[test]
    fn late_data_is_not_missing_data() {
        let asked = std::cell::Cell::new(0);
        let get = || {
            asked.set(asked.get() + 1);
            Ok(asked.get())
        };
        let (data, time) = received(get, |data| *data == 3).unwrap();
        assert_eq!(data, 3);
        assert!(time >= Duration::from_millis(300));
    }

    #[test]
    fn every_check_is_described() {
        let text = include_str!("../../../hardware.toml");
        let table: toml::Table = toml::from_str(text).unwrap();
        let known = table["check"].as_array().unwrap();
        for (name, _) in CHECKS {
            let found = known.iter().find(|one| one["id"].as_str() == Some(name));
            assert_eq!(found.unwrap()["by"].as_str(), Some("command"), "{name}");
        }
    }

    #[test]
    fn adds_a_result_to_the_file() {
        let file = std::env::temp_dir().join(format!("hardware-{}.toml", std::process::id()));
        fs::write(&file, "[[result]]\nsetup = \"old\"\n").unwrap();
        let record = Record {
            setup: "stm32-jlink".into(),
            passed: vec!["program".into()],
            failed: BTreeMap::from([("swo".into(), "said \"no\"".into())]),
            ..Record::default()
        };
        append(&file, &record).unwrap();
        let table: toml::Table = toml::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        fs::remove_file(file).unwrap();
        assert_eq!(table["result"][0]["setup"].as_str(), Some("old"));
        assert_eq!(
            table["result"][1]["failed"]["swo"].as_str(),
            Some("said \"no\"")
        );
    }
}
