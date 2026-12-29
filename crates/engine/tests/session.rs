//! Debugs the demo program on the emulated chip, through the same connection
//! that the window and the command line use. Skipped without QEMU or without a
//! build of the demo.

use std::{
    fs,
    io::{Read as _, Write as _},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use api::*;
use client::Client;

/// Only a computer that is very busy needs so long. Others do not wait for it.
const PATIENCE: Duration = Duration::from_secs(30);

struct Debugger {
    client: Client,
    events: Receiver<Event>,
    folder: PathBuf,
    sources: PathBuf,
}

impl Drop for Debugger {
    fn drop(&mut self) {
        self.client.call(&Shutdown {}).ok();
        fs::remove_dir_all(&self.folder).ok();
    }
}

impl Debugger {
    /// Halts when these threads are in these states. They work for a moment
    /// from time to time, and a halt can hit it.
    fn pause_with(&self, states: &[(&str, ThreadState)]) -> <GetThreads as Request>::Reply {
        for _ in 0..50 {
            self.call(Pause {});
            let threads = self.call(GetThreads {});
            let is_in = |(name, state): &(&str, ThreadState)| {
                let mut all = threads.threads.iter();
                all.any(|one| one.name == *name && one.state == *state)
            };
            if states.iter().all(is_in) {
                return threads;
            }
            self.call(Run {});
            thread::sleep(Duration::from_millis(3));
        }
        panic!("the threads were never in the states {states:?}");
    }

    fn new() -> Option<Self> {
        Self::open("demo", "motor-control.elf", "STM32F407VG")
    }

    fn open(firmware: &str, program: &str, chip: &str) -> Option<Self> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware");
        let demo = dunce::canonicalize(demo.join(firmware)).unwrap();
        let elf = demo.join("build").join(program);
        if tools::find(tools::Tool::Emulator, None).is_none() || !elf.is_file() {
            eprintln!("skipped: QEMU or the demo program is missing");
            return None;
        }
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("blinkwright-engine-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        let mut project = project::Project::default();
        project.target.chip = chip.into();
        project.debug.probe = "emulator".into();
        project.build.program = elf.to_str().unwrap().into();
        project.save(&folder).unwrap();

        let served = dunce::canonicalize(&folder).unwrap();
        thread::spawn(move || engine::serve(&served).unwrap());
        let (sender, events) = channel();
        let begin = Instant::now();
        let client = loop {
            let sender = sender.clone();
            let on_event = move |event| {
                sender.send(event).ok();
            };
            match Client::connect_existing(&folder, on_event) {
                Ok(client) => break client,
                Err(error) if begin.elapsed() > PATIENCE => panic!("{error}"),
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        };
        Some(Self {
            client,
            events,
            folder,
            sources: demo.join("src"),
        })
    }

    fn call<R: Request>(&self, request: R) -> R::Reply
    where
        R::Reply: Send + 'static,
    {
        self.client.call(&request).unwrap()
    }

    fn fails<R: Request>(&self, request: R) -> String
    where
        R::Reply: Send + 'static,
    {
        match self.client.call(&request) {
            Ok(_) => panic!("{} must fail", R::METHOD),
            Err(failure) => failure.message,
        }
    }

    fn event<T>(&self, mut wanted: impl FnMut(Event) -> Option<T>) -> T {
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).expect("an event in time");
            if let Some(found) = wanted(event) {
                return found;
            }
        }
    }

    /// Waits until the program stands, and returns where.
    fn stop(&self) -> Stop {
        self.event(|event| match event {
            Event::State(State::Halted(stop)) => Some(stop),
            _ => None,
        })
    }

    /// Writes the program and waits for `main`.
    fn start(&self) -> Stop {
        self.call(Connect { program: true });
        loop {
            let stop = self.stop();
            if stop.function.as_deref() == Some("main") {
                return stop;
            }
        }
    }

    fn step(&self, kind: StepKind) -> Stop {
        while self.events.try_recv().is_ok() {}
        self.call(Step { kind });
        self.stop()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.sources.join(name)
    }

    fn line(&self, file: &str, text: &str) -> u32 {
        let source = fs::read_to_string(self.file(file)).unwrap();
        let index = source.lines().position(|line| line.contains(text));
        index.unwrap() as u32 + 1
    }

    fn set(&self, file: &str, lines: &[u32]) -> Vec<Breakpoint> {
        self.call(SetBreakpoints {
            file: self.file(file),
            lines: lines.iter().map(|line| (*line).into()).collect(),
        })
    }

    fn set_rule(&self, text: &str, rule: Rule) -> Breakpoint {
        let line = self.line("main.c", text);
        let lines = vec![LineBreakpoint { line, rule }];
        let file = self.file("main.c");
        self.call(SetBreakpoints { file, lines }).remove(0)
    }

    fn set_watchpoint(&self, expression: &str, access: Access, rule: Rule) -> WatchpointStatus {
        let expression = expression.into();
        let watchpoints = vec![Watchpoint {
            expression,
            access,
            rule,
        }];
        self.call(SetWatchpoints { watchpoints }).remove(0)
    }

    fn value(&self, expression: &str) -> String {
        self.call(Evaluate {
            expression: expression.into(),
            frame: 0,
            format: Format::Automatic,
        })
        .text
    }
}

fn line(stop: &Stop) -> u32 {
    stop.location.as_ref().unwrap().line
}

#[test]
fn stops_at_breakpoints_and_goes_on() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let wanted = debugger.line("main.c", "motor_step(&motor");
    let set = debugger.set("main.c", &[wanted, 1]);
    // Known before a chip is connected.
    assert_eq!(set[0].state, BreakpointState::NoCode);
    assert_eq!(set[1].state, BreakpointState::Ready { line: wanted });

    let stop = debugger.start();
    assert_eq!(stop.reason, Reason::Start);
    // The variable before this call needs no code of its own.
    assert_eq!(line(&stop), debugger.line("main.c", "    board_init();"));

    let mut before = None;
    for _ in 0..3 {
        debugger.call(Run {});
        let stop = debugger.stop();
        assert_eq!((stop.reason, line(&stop)), (Reason::Breakpoint, wanted));
        let now: u32 = debugger.value("now").parse().unwrap();
        assert!(before < Some(now), "time goes on between the stops");
        before = Some(now);
    }
    let names = debugger.call(GetStack {});
    assert_eq!(names[0].function, "main");
    assert_eq!(names.last().unwrap().function, "Reset_Handler");

    // Without breakpoints it runs until it is halted.
    debugger.set("main.c", &[]);
    debugger.call(Run {});
    thread::sleep(Duration::from_millis(50));
    assert_eq!(debugger.call(GetStatus {}).state, State::Running);
    assert!(debugger.fails(GetStack {}).contains("halt it"));
    let State::Halted(stop) = debugger.call(Pause {}) else {
        panic!("not halted");
    };
    assert_eq!(stop.reason, Reason::Request);
}

#[test]
fn tells_which_breakpoints_have_no_place() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    debugger.set("main.c", &[debugger.line("main.c", "motor_step(&motor")]);
    debugger.set_watchpoint("ticks_ms", Access::Change, Rule::default());
    let slots = debugger.call(GetSlots {}).unwrap();
    assert_eq!((slots.lines_used, slots.lines), (1, 5));
    assert_eq!((slots.variables_used, slots.variables), (1, 4));
    let lines: Vec<u32> = (1..80).collect();
    let set = debugger.set("main.c", &lines);
    let no_slot = |b: &&Breakpoint| b.state == BreakpointState::NoSlot { limit: 5 };
    assert!(set.iter().any(|b| no_slot(&b)));
    assert!(
        set.iter()
            .any(|b| matches!(b.state, BreakpointState::Ready { .. }))
    );
    assert_eq!(debugger.call(GetSlots {}).unwrap().lines_used, 5);
    debugger.call(Disconnect {});
    assert_eq!(debugger.call(GetSlots {}), None);
}

#[test]
fn steps_through_functions() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let call = debugger.line("main.c", "motor_step(&motor");
    debugger.set("main.c", &[call]);
    debugger.start();
    debugger.call(Run {});
    assert_eq!(line(&debugger.stop()), call);

    let over = debugger.step(StepKind::Over);
    assert_eq!(over.reason, Reason::Step);
    assert_eq!(
        line(&over),
        debugger.line("main.c", "pwm_set_duty(motor.duty)")
    );

    // Around the loop to the same call again. It first calls two others.
    debugger.call(Run {});
    debugger.stop();
    let mut visited = Vec::new();
    for _ in 0..12 {
        let stop = debugger.step(StepKind::Into);
        let function = stop.function.unwrap();
        if function == "motor_step" {
            break;
        }
        visited.push(function);
        if visited.last().unwrap() != "main" {
            debugger.step(StepKind::Out);
        }
    }
    assert!(visited.contains(&"encoder_read_rpm".into()), "{visited:?}");
    assert!(visited.contains(&"shunt_read_ma".into()), "{visited:?}");
    let stack = debugger.call(GetStack {});
    assert_eq!(stack[0].function, "motor_step");
    assert_eq!(stack[1].function, "main");
    let locals = debugger.call(GetLocals {
        frame: 0,
        format: Format::Automatic,
    });
    assert!(locals.iter().any(|local| local.name == "motor"));

    let out = debugger.step(StepKind::Out);
    assert_eq!(out.function.as_deref(), Some("main"));
    // The call is the last instruction of its line.
    assert!((call..=call + 1).contains(&line(&out)));
}

#[test]
fn steps_over_a_line_that_waits() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    // `board_init` waits for clocks and takes many instructions.
    let begin = Instant::now();
    let stop = debugger.step(StepKind::Over);
    assert_eq!(line(&stop), debugger.line("main.c", "motor_init(&motor"));
    assert!(begin.elapsed() < Duration::from_secs(2));

    let before = stop.address;
    let stop = debugger.step(StepKind::Instruction);
    assert!((2..=4).contains(&(stop.address - before)));

    let target = debugger.line("main.c", "update_led(now);");
    debugger.call(RunTo {
        file: debugger.file("main.c"),
        line: target,
    });
    assert_eq!(line(&debugger.stop()), target);
}

#[test]
fn reads_and_changes_variables() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    debugger.call(Run {});
    thread::sleep(Duration::from_millis(100));
    // Variables with a fixed place are visible while the program runs.
    let time = || debugger.value("ticks_ms").parse::<u32>().unwrap();
    let before = time();
    // On a busy computer, the emulated chip can stand still for a moment.
    let begin = Instant::now();
    while time() <= before {
        assert!(
            begin.elapsed() < Duration::from_secs(10),
            "time stands still"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        debugger
            .fails(Evaluate {
                expression: "last_control".into(),
                frame: 0,
                format: Format::Automatic
            })
            .contains("last_control")
    );

    debugger.call(Pause {});
    let assign = |expression: &str, value: &str| {
        debugger.call(Assign {
            expression: expression.into(),
            value: value.into(),
            frame: 0,
        })
    };
    assert_eq!(assign("ticks_ms", "123456").text, "123456");
    let motor = debugger.call(Evaluate {
        expression: "motor".into(),
        frame: 0,
        format: Format::Automatic,
    });
    assert!(motor.children.len() > 3);
    for child in &motor.children {
        debugger.value(&child.expression);
    }

    let memory = debugger.call(ReadMemory {
        address: "&ticks_ms".into(),
        length: 4,
    });
    assert_eq!(memory.data, 123_456u32.to_le_bytes());
    debugger.call(WriteMemory {
        address: "ticks_ms".into(),
        data: vec![1, 0, 0, 0],
    });
    assert_eq!(debugger.value("ticks_ms"), "1");
    let shown = |format| {
        let (expression, frame) = ("ticks_ms".into(), 0);
        let request = Evaluate {
            expression,
            frame,
            format,
        };
        debugger.call(request).text
    };
    assert_eq!(shown(Format::Hex), "0x00000001");
    assert!(shown(Format::Binary).starts_with("0b") && shown(Format::Binary).ends_with("01"));

    let registers = debugger.call(GetRegisters {});
    assert_eq!(registers[15].name, "pc");
    assert_eq!(
        registers.len(),
        19 + 32,
        "the core has a floating point unit"
    );
    debugger.call(WriteRegister {
        name: "r9".into(),
        value: 77,
    });
    assert_eq!(debugger.value("$r9"), "77");

    let statics = debugger.call(ListStatics {});
    assert!(statics.iter().any(|s| s.name == "motor"));
    // Nothing is at this address.
    assert!(
        debugger
            .fails(ReadMemory {
                address: "0xC0000000".into(),
                length: 4
            })
            .contains("read")
    );
}

/// Compiles a program of `tests/data` for the emulated chip.
fn compile(name: &str) -> Option<PathBuf> {
    compile_as(name, name, &["--specs=rdimon.specs"])
}

/// The same with other options. `output` keeps several programs apart.
fn compile_as(name: &str, output: &str, options: &[&str]) -> Option<PathBuf> {
    let compiler = tools::find(tools::Tool::Compiler, None)?;
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/demo");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let output =
        std::env::temp_dir().join(format!("blinkwright-{output}-{}.elf", std::process::id()));
    let result = Command::new(compiler)
        .args(["-mcpu=cortex-m4", "-mthumb", "-g", "-Og", "-nostartfiles"])
        .args(options)
        .arg("-T")
        .arg(demo.join("stm32f407.ld"))
        .arg("-Wl,--defsym=end=_bss_end")
        .arg(demo.join("src/startup.c"))
        .arg(source.join(format!("{name}.c")))
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    let problems = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{problems}");
    Some(output)
}

#[test]
fn prints_through_the_debugger() {
    let Some(program) = compile("semihosting") else {
        eprintln!("skipped: the compiler is missing");
        return;
    };
    let path = program.to_str().unwrap();
    let Some(debugger) = Debugger::open("demo", path, "STM32F407VG") else {
        return;
    };
    debugger.start();
    // A step over a function that prints is still one step.
    for _ in 0..3 {
        debugger.step(StepKind::Over);
    }
    assert_eq!(debugger.value("opened"), "0");
    debugger.call(Run {});
    let mut text = String::new();
    let stop = debugger.event(|event| match event {
        Event::Log(log) => {
            text += &log.text;
            None
        }
        Event::State(State::Halted(stop)) => Some(stop),
        _ => None,
    });
    assert_eq!(
        stop.explanation,
        ["The program has ended with the code 3"],
        "{stop:?}"
    );
    assert_eq!(text, "ü\nopened 0, input -1\n");
    fs::remove_file(program).unwrap();
}

#[test]
fn a_saved_state_shows_the_same_without_the_chip() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let file = debugger.folder.join("state.bwstate");
    let save = || SaveState { file: file.clone() };
    assert!(debugger.fails(save()).contains("no chip is connected"));
    debugger.start();
    debugger.call(Run {});
    assert!(debugger.fails(save()).contains("halt it"));
    // Somewhere with several functions and an unusual content.
    while debugger.events.try_recv().is_ok() {}
    debugger.set("main.c", &[debugger.line("main.c", "motor_step(&motor")]);
    debugger.stop();
    debugger.step(StepKind::Into);
    debugger.call(Assign {
        expression: "ticks_ms".into(),
        value: "123456".into(),
        frame: 0,
    });
    let look = || {
        let State::Halted(stop) = debugger.call(GetStatus {}).state else {
            panic!("it is not halted");
        };
        let locals = |frame| {
            debugger.call(GetLocals {
                frame,
                format: Format::Automatic,
            })
        };
        let assembly = debugger.call(GetAssembly {
            place: String::new(),
        });
        let memory = debugger.call(DescribeMemory {
            address: "&motor".into(),
            length: 64,
            format: Format::Automatic,
        });
        (
            (stop.reason, stop.address, stop.function, stop.location),
            debugger.call(GetStack {}),
            (locals(0), locals(1)),
            debugger.call(GetRegisters {}),
            debugger.value("ticks_ms"),
            assembly,
            memory,
        )
    };
    let before = look();
    assert!(before.1.len() > 1);
    fs::write(&file, "int main(void);").unwrap();
    assert!(debugger.fails(save()).contains("choose another name"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "int main(void);");
    fs::remove_file(&file).unwrap();
    debugger.call(save());
    debugger.call(save());
    debugger.call(Disconnect {});

    let status = debugger.call(OpenState { file: file.clone() });
    let connection = status.connection.unwrap();
    assert!(connection.saved);
    assert_eq!(connection.description, "Saved state state.bwstate");
    assert_eq!(before, look());
    // The program of the project is another one now, but not here.
    for error in [
        debugger.fails(Run {}),
        debugger.fails(Step {
            kind: StepKind::Over,
        }),
        debugger.fails(Reset { halt: true }),
        debugger.fails(Assign {
            expression: "ticks_ms".into(),
            value: "1".into(),
            frame: 0,
        }),
    ] {
        assert!(error.contains("saved state"), "{error}");
    }
    assert_eq!(before, look(), "nothing has changed");
    assert!(debugger.fails(save()).contains("already"));
    let missing = debugger.fails(ReadMemory {
        address: "0x60000000".into(),
        length: 4,
    });
    assert!(missing.contains("was not saved"), "{missing}");

    // Back to the chip, with the program of the project.
    debugger.start();
    assert!(!debugger.call(GetStatus {}).connection.unwrap().saved);
    // A state of another chip would show wrong names of registers.
    let mut project = project::Project::load(&debugger.folder).unwrap();
    project.target.chip = "STM32F401RE".into();
    project.save(&debugger.folder).unwrap();
    let error = debugger.fails(OpenState { file });
    assert!(error.contains("STM32F407VG"), "{error}");
    assert!(debugger.call(GetStatus {}).connection.is_some());
}

#[test]
fn follows_variables_while_the_program_runs() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    debugger.call(SetWatch {
        expressions: vec![
            "motor.speed_rpm".into(),
            "ticks_ms".into(),
            "nothing".into(),
        ],
        rate: 200,
        format: Format::Automatic,
    });
    debugger.call(Run {});
    let mut points = Vec::new();
    let mut texts = Vec::new();
    let mut rate = 0.0;
    // A slow or busy computer needs longer for them, and for the motor to turn.
    let turns = |texts: &[Watched]| matches!(texts.first(), Some(Watched::Value(speed)) if speed.number > Some(0.0));
    while points.len() <= 80 || !turns(&texts) {
        let samples = debugger.event(|event| match event {
            Event::Samples(samples) if samples.rate > 0.0 => Some(samples),
            _ => None,
        });
        points.extend(samples.points);
        rate = samples.rate;
        if !samples.values.is_empty() {
            texts = samples.values;
        }
    }
    // Never more than asked for. How many fewer depends on the computer.
    assert!(rate <= 250.0, "{rate} samples per second");
    assert!(points.is_sorted_by_key(|point| point.values[1]));
    assert!(points.is_sorted_by(|a, b| a.time < b.time));
    assert!(matches!(&texts[2], Watched::Error(why) if why.contains("nothing")));
}

#[test]
fn shows_text_from_the_program() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    debugger.call(Run {});
    let text = debugger.event(|event| match event {
        Event::Log(log) => Some(log.text),
        _ => None,
    });
    assert!(!text.trim().is_empty());
    let why = debugger.fails(SendLog { text: "x".into() });
    assert_eq!(why, "the program has no RTT input");
}

#[test]
fn starts_again_and_disconnects() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    assert!(debugger.fails(Run {}).contains("no chip is connected"));
    debugger.start();
    let status = debugger.call(GetStatus {});
    assert_eq!(status.connection.unwrap().core, "Cortex-M4");
    let State::Halted(stop) = debugger.call(Reset { halt: true }) else {
        panic!("not halted");
    };
    assert_eq!(stop.function.as_deref(), Some("Reset_Handler"));
    debugger.call(Reset { halt: false });
    assert_eq!(debugger.call(GetStatus {}).state, State::Running);
    debugger.call(Disconnect {});
    let status = debugger.call(GetStatus {});
    assert_eq!(
        (status.connection, status.state),
        (None, State::Disconnected)
    );
}

#[test]
fn two_clients_see_the_same_session() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let (sender, events) = channel();
    let other = Client::connect_existing(&debugger.folder, move |event| {
        sender.send(event).ok();
    })
    .unwrap();
    debugger.start();
    other.call(&Run {}).unwrap();
    assert_eq!(debugger.call(GetStatus {}).state, State::Running);
    debugger.call(Pause {});
    let halted = |event: &Event| matches!(event, Event::State(State::Halted(_)));
    while !halted(&events.recv_timeout(PATIENCE).unwrap()) {}
    // Leaving does not disturb the others.
    drop(other);
    while events.recv_timeout(PATIENCE).unwrap() != Event::Closed {}
    assert!(debugger.call(GetStatus {}).state.is_halted());

    let (sender, events) = channel();
    let again = Client::connect_existing(&debugger.folder, move |event| {
        sender.send(event).ok();
    })
    .unwrap();
    assert_eq!(again.call(&GetProtocol {}).unwrap(), VERSION);
    assert!(again.call(&GetStatus {}).unwrap().state.is_halted());
    assert!(events.try_recv().is_err());
    debugger.call(Run {});
    // The target may already have written RTT data when the engine reports Run.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero());
        match events.recv_timeout(left).unwrap() {
            Event::Log(_) => continue,
            event => {
                assert_eq!(event, Event::State(State::Running));
                break;
            }
        }
    }
    debugger.call(Pause {});
}

#[cfg(unix)]
#[test]
fn slow_socket_gets_a_gap_and_a_reply_after_build_output() {
    use interprocess::local_socket::prelude::*;
    use std::io::{BufRead as _, BufReader};

    let Some(debugger) = Debugger::new() else {
        return;
    };
    let mut project = project::Project::load(&debugger.folder).unwrap();
    // A client that never reads would have exceeded the old 4096-line queue.
    let lines = 6000;
    fs::write(
        debugger.folder.join("output.txt"),
        format!("{}\n", "x".repeat(1024)).repeat(lines),
    )
    .unwrap();
    project.build.command = "cat output.txt".into();
    project.save(&debugger.folder).unwrap();
    let mut slow = engine::connect_socket(&debugger.folder).unwrap();
    slow.set_recv_timeout(Some(PATIENCE)).unwrap();
    let request = |id| Message::request(id, &GetProtocol {}).to_line();
    slow.write_all(request(1).as_bytes()).unwrap();
    let mut reader = BufReader::new(slow);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Message>(&line).unwrap().id, Some(1));

    assert!(debugger.call(RunBuild {}).success);
    assert_eq!(debugger.call(GetProtocol {}), VERSION);
    reader.get_mut().write_all(request(2).as_bytes()).unwrap();
    let (mut output, mut omitted) = (0, 0);
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        let message: Message = serde_json::from_str(&line).unwrap();
        if message.id == Some(2) {
            assert_eq!(message.result.unwrap(), VERSION);
            break;
        }
        match message.into_event() {
            Some(Event::Dropped(n)) => omitted += n as usize,
            Some(Event::Output(text)) if !text.text.starts_with('$') => output += 1,
            _ => {}
        }
    }
    assert!(omitted > 0);
    assert_eq!(output + omitted, lines);
}

#[test]
fn builds_and_reports_errors() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let mut project = project::Project::load(&debugger.folder).unwrap();
    project.build.command = if cfg!(windows) {
        "echo a.c:3:7: error: wrong& exit 1".into()
    } else {
        "echo 'a.c:3:7: error: wrong'; exit 1".into()
    };
    project.save(&debugger.folder).unwrap();
    let report = debugger.call(RunBuild {});
    assert!(!report.success);
    let problem = &report.problems[0];
    assert_eq!((problem.line, problem.column), (3, 7));
    assert!(problem.file.ends_with("a.c"));
    let text = debugger.event(|event| match event {
        Event::Output(output) if !output.text.starts_with('$') => Some(output.text),
        _ => None,
    });
    assert!(text.contains("wrong"));
    let reason = debugger
        .client
        .call(&Connect { program: true })
        .unwrap_err();
    assert!(reason.message.contains("last build failed"));
    assert!(debugger.client.call(&WriteProgram {}).is_err());
    project.build.command = "echo ready".into();
    project.save(&debugger.folder).unwrap();
    assert!(debugger.call(RunBuild {}).success);
    debugger.start();
}

#[test]
fn reads_and_changes_peripherals() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    // Other packages, such as the Pico SDK, bring files of their own chips.
    let chip = "STM32F407VG";
    let installed = peripherals::best_file(chip, &tools::register_files());
    if installed.or(tools::downloaded_registers(chip)).is_none() {
        eprintln!("skipped: no description of the registers is on this computer");
        return;
    }
    let list = debugger.call(ListPeripherals {});
    assert!(list.iter().any(|entry| entry.name == "TIM2"));
    let found = debugger.call(FindRegisters {
        text: "tim2.arr".into(),
    });
    assert_eq!(found[0].path, "TIM2.ARR");
    let explain = |code: &str| debugger.call(ExplainRegister { code: code.into() });
    let meaning = explain("TIM_CR1_CEN").unwrap();
    assert_eq!(meaning.register.name, "CR1");
    assert_eq!(meaning.field.unwrap().name, "CEN");
    assert_eq!(explain("motor->speed"), None);
    let name = || "TIM2".to_owned();
    assert!(
        debugger
            .fails(ReadPeripheral { path: name() })
            .contains("no chip")
    );
    debugger.start();
    let registers = debugger.call(DescribePeripheral { name: name() });
    let value = |register: &str| {
        let values = debugger.call(ReadPeripheral { path: name() });
        assert_eq!(values.len(), registers.len());
        values.iter().find(|v| v.name == register).unwrap().value
    };
    let write = |path: &str, value: &str| WritePeripheral {
        path: path.into(),
        value: value.into(),
    };
    debugger.call(write("TIM2.ARR", "0x1234"));
    assert_eq!(value("ARR"), Some(0x1234));
    // A field changes nothing else.
    debugger.call(write("TIM2.DIER.UIE", "1"));
    debugger.call(write("tim2.dier.cc2ie", "1"));
    assert_eq!(value("DIER"), Some(0b101));
    debugger.call(write("TIM2.DIER.UIE", "0"));
    assert_eq!(value("DIER"), Some(0b100));
    let error = debugger.fails(write("TIM2.DIER.UIE", "2"));
    assert!(error.contains("largest value"), "{error}");

    // Received data is read only when asked for.
    let data = |path: &str| {
        let values = debugger.call(ReadPeripheral { path: path.into() });
        values.iter().find(|v| v.name == "DR").unwrap().value
    };
    assert_eq!(data("USART2"), None);
    assert!(data("USART2.DR").is_some());
}

#[test]
fn stops_only_when_a_condition_is_true() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let when = |condition: &str, skip| Rule {
        condition: condition.into(),
        skip,
        message: String::new(),
    };
    let wrong = debugger.set_rule("motor_step(&motor", when("nows > 3", 0));
    assert!(matches!(wrong.state, BreakpointState::Wrong { why } if why.contains("nows")));

    // `now` is a local variable.
    let set = debugger.set_rule("motor_step(&motor", when("now % 10 == 0 && now > 20", 0));
    assert!(matches!(set.state, BreakpointState::Ready { .. }));
    debugger.start();
    for _ in 0..2 {
        debugger.call(Run {});
        let stop = debugger.stop();
        assert_eq!((stop.reason, line(&stop)), (Reason::Breakpoint, set.line));
        let now: u32 = debugger.value("now").parse().unwrap();
        assert!(now > 20 && now.is_multiple_of(10), "{now}");
    }
    assert_eq!(debugger.call(ListBreakpoints {})[0].hits, 2);

    // Counts from the beginning, because the rule is another one.
    debugger.set_rule("motor_step(&motor", when("", 5));
    let before: u32 = debugger.value("now").parse().unwrap();
    debugger.call(Run {});
    debugger.stop();
    let now: u32 = debugger.value("now").parse().unwrap();
    assert!(now >= before + 6, "{before} to {now}");
    assert_eq!(debugger.call(ListBreakpoints {})[0].hits, 6);

    // Something that has no result must not stay hidden.
    debugger.set_rule("motor_step(&motor", when("1 / (now - now) > 0", 0));
    debugger.call(Run {});
    assert!(debugger.stop().explanation[0].contains("division by zero"));
}

#[test]
fn prints_messages_without_stopping() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    debugger.set_rule(
        "motor_step(&motor",
        Rule {
            message: "now {now}, speed {motor.speed_rpm}".into(),
            ..Rule::default()
        },
    );
    debugger.call(Run {});
    let mut messages = Vec::new();
    while messages.len() < 20 {
        messages.extend(debugger.event(|event| match event {
            Event::Messages(messages) => Some(messages),
            Event::State(state) => {
                assert_eq!(state, State::Running);
                None
            }
            _ => None,
        }));
    }
    assert!(messages[0].text.starts_with("now "), "{:?}", messages[0]);
    assert!(messages.is_sorted_by(|a, b| a.time < b.time));
    let texts: std::collections::HashSet<_> = messages.iter().map(|m| &m.text).collect();
    assert_eq!(texts.len(), messages.len(), "each pass prints once");
    assert_eq!(debugger.call(GetStatus {}).state, State::Running);

    // A step to this line prints it once too, and stops because of the step.
    let State::Halted(_) = debugger.call(Pause {}) else {
        panic!("not halted");
    };
    let wanted = debugger.line("main.c", "motor_step(&motor");
    let hits = debugger.call(ListBreakpoints {})[0].hits;
    while debugger.events.try_recv().is_ok() {}
    debugger.call(RunTo {
        file: debugger.file("main.c"),
        line: wanted,
    });
    let stop = debugger.stop();
    assert_eq!((stop.reason, line(&stop)), (Reason::Step, wanted));
    assert_eq!(debugger.call(ListBreakpoints {})[0].hits, hits + 1);
}

#[test]
fn stops_when_a_variable_changes() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let state = |expression: &str| {
        let set = debugger.set_watchpoint(expression, Access::Change, Rule::default());
        set.state
    };
    assert!(matches!(state("nothing"), BreakpointState::Wrong { .. }));
    assert!(matches!(state("now"), BreakpointState::Wrong { .. }));
    assert_eq!(state("ticks_ms"), BreakpointState::Ready { line: 0 });

    // The start of the program clears it, which is no reason to stop.
    let stop = debugger.start();
    assert_eq!(stop.function.as_deref(), Some("main"));
    debugger.call(Run {});
    let stop = debugger.stop();
    assert_eq!(stop.reason, Reason::Watchpoint);
    assert_eq!(
        stop.function.as_deref(),
        Some("SysTick_Handler"),
        "{stop:?}"
    );
    assert_eq!(stop.explanation, ["ticks_ms changed from 0 to 1"]);
    debugger.call(Run {});
    let stop = debugger.stop();
    assert_eq!(stop.explanation, ["ticks_ms changed from 1 to 2"]);

    debugger.set_watchpoint(
        "ticks_ms",
        Access::Write,
        Rule {
            condition: "ticks_ms == 50".into(),
            ..Rule::default()
        },
    );
    debugger.call(Run {});
    debugger.stop();
    assert_eq!(debugger.value("ticks_ms"), "50");

    // `main` reads it in a loop.
    debugger.set_watchpoint("ticks_ms", Access::Read, Rule::default());
    debugger.call(Run {});
    let stop = debugger.stop();
    assert!(stop.explanation[0].contains("was read"), "{stop:?}");

    // A step over a call that changes it stops inside. The LED is a register.
    debugger.set_watchpoint("motor", Access::Change, Rule::default());
    debugger.set("main.c", &[debugger.line("main.c", "motor_step(&motor")]);
    debugger.call(Run {});
    while debugger.stop().reason != Reason::Breakpoint {
        debugger.call(Run {});
    }
    let stop = debugger.step(StepKind::Over);
    assert_eq!(stop.reason, Reason::Watchpoint);
    assert_eq!(stop.function.as_deref(), Some("motor_step"));

    let all = debugger.call(SetWatchpoints {
        watchpoints: ["motor", "ticks_ms", "motor.duty", "*(uint32_t *)0x40020C14"]
            .map(|expression| Watchpoint {
                expression: expression.into(),
                ..Watchpoint::default()
            })
            .into(),
    });
    let full = |w: &&WatchpointStatus| w.state == BreakpointState::NoSlot { limit: 4 };
    assert!(all.iter().any(|w| full(&w)), "{all:?}");
    debugger.call(SetWatchpoints {
        watchpoints: Vec::new(),
    });
    debugger.set("main.c", &[]);
    debugger.call(Run {});
    thread::sleep(Duration::from_millis(100));
    assert_eq!(debugger.call(GetStatus {}).state, State::Running);
}

#[test]
fn shows_the_instructions_with_their_source() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let read = |place: &str| {
        debugger.call(GetAssembly {
            place: place.into(),
        })
    };
    // Works before a chip is connected.
    let main = read("main");
    assert_eq!(main.function.as_deref(), Some("main"));
    let call = main.instructions.iter().find(|i| i.target.is_some());
    assert_eq!(call.unwrap().name, "bl");
    let sources = main.instructions.iter().filter_map(|i| i.source.as_deref());
    assert!(sources.clone().any(|source| source == "board_init();"));
    let fault = debugger.fails(GetAssembly {
        place: "nothing".into(),
    });
    assert!(fault.contains("nothing"), "{fault}");

    let stop = debugger.start();
    let here = read("");
    assert_eq!(here, main);
    assert!(here.instructions.iter().any(|i| i.address == stop.address));

    // Code that is only in the memory of the chip: nop, then bx lr.
    debugger.call(WriteMemory {
        address: "0x20001000".into(),
        data: vec![0x00, 0xBF, 0x70, 0x47],
    });
    let code = read("0x20001000");
    assert_eq!(code.function, None);
    let names: Vec<_> = code.instructions.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names[..2], ["nop", "bx"]);
}

#[test]
fn searches_fills_saves_and_compares_memory() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    let address = "0x20002000".to_owned();
    debugger.call(FillMemory {
        address: address.clone(),
        length: 10_001,
        data: vec![0xAB, 0xCD],
    });
    debugger.call(WriteMemory {
        address: "0x20003000".into(),
        data: vec![1, 2, 3],
    });
    let found = debugger.call(FindMemory {
        first_only: false,
        address: address.clone(),
        length: 10_000,
        data: vec![2, 3],
    });
    assert_eq!((found.found, found.end), (vec![0x2000_3001], None));

    let file = debugger.folder.join("memory.bin");
    debugger.call(SaveMemory {
        address: address.clone(),
        length: 10_001,
        file: file.clone(),
    });
    assert_eq!(fs::metadata(&file).unwrap().len(), 10_001);
    let compare = || {
        debugger.call(CompareMemory {
            address: address.clone(),
            file: Some(file.clone()),
        })
    };
    assert!(compare().differences.is_empty());
    debugger.call(WriteMemory {
        address: "0x20003001".into(),
        data: vec![9],
    });
    let result = compare();
    assert_eq!(result.compared, 10_001);
    assert_eq!(
        result.differences,
        [Difference {
            address: 0x2000_3001,
            length: 1,
            wanted: vec![2],
            found: vec![9],
        }]
    );
    // The flash has the compiled program.
    let flash = debugger.call(CompareMemory {
        address: String::new(),
        file: None,
    });
    assert!(flash.compared > 1000 && flash.differences.is_empty());
}

#[test]
fn measures_the_stack() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    let before = debugger.call(GetStackUse { quick: false });
    assert_eq!(before.top, 0x2002_0000);
    assert_eq!((before.below.as_str(), before.highest), ("variables", None));
    let used = before.used.unwrap();
    assert!(used > 0 && used < 200 && !before.overflow, "{before:?}");

    let begin = debugger.call(MeasureStack {});
    assert_eq!(begin.highest, Some(used));
    debugger.call(Run {});
    thread::sleep(Duration::from_millis(200));
    // Functions and interrupts need more than `main` alone. It can be read
    // while the program runs.
    let after = debugger.call(GetStackUse { quick: false });
    assert_eq!(after.used, None);
    let highest = after.highest.unwrap();
    assert!(highest > used && highest < 1000, "{after:?}");
    assert!(debugger.fails(MeasureStack {}).contains("halt"));
}

#[test]
fn a_refused_step_lets_the_program_run() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    debugger.call(Run {});
    let kind = StepKind::Over;
    assert!(debugger.fails(Step { kind }).contains("halt"));
    let (file, line) = (debugger.file("main.c"), 1);
    assert!(debugger.fails(RunTo { file, line }).contains("halt"));
    assert_eq!(debugger.call(GetStatus {}).state, State::Running);
}

/// The program goes through the flash controller of the chip, and the small
/// core has fewer instructions and registers.
#[test]
fn debugs_a_nordic_chip() {
    let open = || Debugger::open("microbit", "running-light.elf", "nRF51822_xxAA");
    let Some(debugger) = open() else {
        return;
    };
    debugger.start();
    let connection = debugger.call(GetStatus {}).connection.unwrap();
    assert_eq!(connection.core, "Cortex-M0");
    assert_eq!(connection.device.as_deref(), Some("nRF51"));
    let flash = debugger.call(CompareMemory {
        address: String::new(),
        file: None,
    });
    assert!(flash.compared > 400 && flash.differences.is_empty());
    assert_eq!(debugger.value("rounds"), "100");

    let line = debugger.line("main.c", "rounds++;");
    debugger.set("main.c", &[line]);
    debugger.call(Run {});
    let stop = debugger.stop();
    assert_eq!(stop.function.as_deref(), Some("next_light"));
    debugger.step(StepKind::Over);
    assert_eq!(debugger.value("rounds"), "101");
    let stack = debugger.call(GetStack {});
    let names: Vec<_> = stack.iter().map(|f| f.function.as_str()).collect();
    assert_eq!(names[..2], ["next_light", "main"]);
    assert!(
        debugger
            .call(GetRegisters {})
            .iter()
            .all(|r| r.name != "s0")
    );
    debugger.set("main.c", &[]);

    let rule = Rule::default();
    debugger.set_watchpoint("position", Access::Change, rule);
    debugger.call(Run {});
    assert_eq!(debugger.stop().reason, Reason::Watchpoint);
    // Writing the same program again changes nothing.
    debugger.start();
    assert_eq!(debugger.value("rounds"), "100");
}

/// A socket takes the place of the board.
#[test]
fn explains_addresses_in_serial_text() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.start();
    let frame = debugger.call(GetStack {}).remove(0);
    debugger.call(Disconnect {});

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let request = OpenSerial {
        port: format!("socket://{}", listener.local_addr().unwrap()),
        baud: None,
        format: None,
        reset: false,
    };
    let state = debugger.call(request);
    assert_eq!((state.baud, state.format.as_str()), (115_200, "8N1"));
    let (mut board, _) = listener.accept().unwrap();
    write!(
        board,
        "crash at 0x{:08x} and 0xa5a5a5a5\r\n> ",
        frame.address
    )
    .unwrap();
    let mut text = String::new();
    while !text.ends_with("> ") {
        text += &debugger.event(|event| match event {
            Event::Received(output) => Some(output.text),
            _ => None,
        });
    }
    let line = frame.location.unwrap().line;
    let place = text.lines().nth(1).unwrap();
    assert!(place.starts_with(&format!("--- 0x{:08x}: main at ", frame.address)));
    assert!(place.ends_with(&format!("main.c:{line}")), "{place}");

    debugger.call(SendSerial {
        text: "go\n".into(),
    });
    let mut sent = [0; 3];
    board.read_exact(&mut sent).unwrap();
    assert_eq!(&sent, b"go\n");
    drop(board);
    debugger.event(|event| match event {
        Event::Serial(state) if !state.problem.is_empty() => Some(()),
        _ => None,
    });
    assert!(
        debugger
            .fails(SendSerial { text: "go".into() })
            .contains("open")
    );
}

#[test]
fn writes_a_program_without_debugging() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    debugger.call(WriteProgram {});
    // The window goes to the debugger only if debugging follows.
    let mut purposes = Vec::new();
    debugger.event(|event| {
        if let Event::State(State::Busy { debugs, .. }) = event {
            purposes.push(debugs);
            return None;
        }
        let is_end = event == Event::State(State::Disconnected) && !purposes.is_empty();
        is_end.then_some(())
    });
    assert!(!purposes.contains(&true), "{purposes:?}");
    assert_eq!(debugger.call(GetStatus {}).state, State::Disconnected);

    // A bootloader that is not there, and one in the place of the program.
    let mut project = project::Project::load(&debugger.folder).unwrap();
    project.build.extra = vec!["boot.hex".into()];
    project.save(&debugger.folder).unwrap();
    assert!(debugger.fails(WriteProgram {}).contains("Cannot find"));
    let four_bytes = ":020000040800F2\n:0400000001020304F2\n:00000001FF\n";
    fs::write(debugger.folder.join("boot.hex"), four_bytes).unwrap();
    let reason = debugger.fails(WriteProgram {});
    assert!(reason.contains("Two parts of the program use"), "{reason}");
}

#[test]
fn knows_the_stack_of_a_program_without_variables() {
    let Some(program) = compile("no_variables") else {
        eprintln!("skipped: the compiler is missing");
        return;
    };
    let path = program.to_str().unwrap();
    let Some(debugger) = Debugger::open("demo", path, "STM32F407VG") else {
        return;
    };
    debugger.start();
    let stack = debugger.call(GetStackUse { quick: true });
    assert_eq!((stack.limit, stack.top), (0x2000_0000, 0x2002_0000));
    fs::remove_file(program).unwrap();
}

#[test]
fn shows_the_line_that_calls_an_inlined_function() {
    let Some(program) = compile("inlined") else {
        eprintln!("skipped: the compiler is missing");
        return;
    };
    let path = program.to_str().unwrap();
    let Some(mut debugger) = Debugger::open("demo", path, "STM32F407VG") else {
        return;
    };
    debugger.sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let place = |stop: &Stop| {
        let file = &stop.location.as_ref().unwrap().file;
        let file = file.file_name().unwrap().to_string_lossy().into_owned();
        (file, line(stop), stop.function.clone().unwrap())
    };
    let at = |file: &str, text: &str, function: &str| {
        (file.to_owned(), debugger.line(file, text), function.into())
    };
    let ready = at("inlined.c", "is_ready(3)", "main");
    let toggle = at("inlined.c", "toggle(&value)", "main");
    let after = at("inlined.c", "after the call", "main");

    assert_eq!(place(&debugger.start()), ready);
    assert_eq!(debugger.call(GetStack {})[0].function, "main");
    // Into it nothing has to run, and out of it no instruction returns.
    let inside = debugger.step(StepKind::Into);
    assert_eq!(
        place(&inside),
        at("inlined.h", "value = wanted", "is_ready")
    );
    assert_eq!(debugger.call(GetStack {})[1].function, "main");
    assert_eq!(place(&debugger.step(StepKind::Out)), ready);

    debugger.set("inlined.c", &[toggle.1]);
    debugger.call(Run {});
    assert_eq!(place(&debugger.stop()), toggle);
    assert_eq!(place(&debugger.step(StepKind::Over)), after);
    debugger.call(Run {});
    assert_eq!(place(&debugger.stop()), toggle);

    // A breakpoint inside of one shows that place.
    let write = at("inlined.h", "*place = number;", "write_twice");
    debugger.set("inlined.c", &[]);
    debugger.set("inlined.h", &[write.1]);
    debugger.call(Run {});
    assert_eq!(place(&debugger.stop()), write);
    let next = at("inlined.h", "*place = number + 1;", "write_twice");
    assert_eq!(place(&debugger.step(StepKind::Over)), next);
    assert_eq!(place(&debugger.step(StepKind::Over)), after);
    fs::remove_file(program).unwrap();
}

#[test]
fn erases_the_chip_only_with_its_name() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let erase = |confirm: &str| EraseChip {
        confirm: confirm.into(),
    };
    debugger.call(Connect { program: true });
    assert!(debugger.fails(erase("yes")).contains("STM32F407VG"));
    let connected = debugger.call(GetStatus {}).state;
    assert_ne!(connected, State::Disconnected, "a refusal changes nothing");

    debugger.call(erase("stm32f407vg"));
    assert_eq!(debugger.call(GetStatus {}).state, State::Disconnected);
    debugger.call(Connect { program: true });

    let mut project = project::Project::load(&debugger.folder).unwrap();
    project.target.chip = "ESP32-C3".into();
    project.save(&debugger.folder).unwrap();
    let reason = debugger.fails(erase("ESP32-C3"));
    assert!(
        reason.contains("only with an STM32 or a Nordic"),
        "{reason}"
    );
}

#[test]
fn cancels_build_descendants_without_programming_an_old_image() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    assert!(
        debugger
            .fails(CancelBuild { own_only: false })
            .contains("no build")
    );
    let mut project = project::Project::load(&debugger.folder).unwrap();
    project.build.command = if cfg!(windows) {
        "echo started& ping -n 31 127.0.0.1 >nul".into()
    } else {
        "sleep 30 & echo started; wait".into()
    };
    project.save(&debugger.folder).unwrap();
    let (sender, receiver) = channel();
    debugger
        .client
        .request(&RunBuild {}, move |answer| sender.send(answer).unwrap());
    debugger.event(|event| match event {
        Event::Output(line) if line.text.trim() == "started" => Some(()),
        _ => None,
    });
    let (told, events) = channel();
    let other = Client::connect_existing(&debugger.folder, move |event| {
        told.send(event).ok();
    })
    .unwrap();
    assert!(other.call(&GetStatus {}).unwrap().building);
    let refused = other.call(&RunBuild {}).unwrap_err().message;
    assert!(refused.contains("already being built"), "{refused}");
    assert!(other.call(&CancelBuild { own_only: true }).is_err());
    other.call(&CancelBuild { own_only: false }).unwrap();
    let report = receiver.recv_timeout(PATIENCE).unwrap().unwrap();
    assert!(report.cancelled && !report.success);
    let limit = PATIENCE;
    let seen = std::iter::from_fn(|| events.recv_timeout(limit).ok());
    let mut ended = seen.filter_map(|event| match event {
        Event::Built(report) => Some(report),
        _ => None,
    });
    assert_eq!(ended.next(), Some(report));
    assert!(!other.call(&GetStatus {}).unwrap().building);
    assert!(
        debugger
            .fails(WriteProgram {})
            .contains("last build failed")
    );
    project.build.command = "echo ready".into();
    project.save(&debugger.folder).unwrap();
    let report = debugger.call(RunBuild {});
    assert!(report.success && !report.cancelled);
}

#[cfg(unix)]
#[test]
fn cancel_does_not_wait_for_detached_pipe_holders() {
    // The test executable doubles as a tool that leaves the compiler's
    // process group while keeping both output descriptors open.
    if std::env::var_os("BLINKWRIGHT_TEST_PIPE_HOLDER").is_some() {
        rustix::process::setsid().unwrap();
        fs::write("holding", "").unwrap();
        let start = Instant::now();
        while !Path::new("release").exists() && start.elapsed() < Duration::from_secs(8) {
            thread::sleep(Duration::from_millis(20));
        }
        fs::write("released", "").unwrap();
        return;
    }
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let mut project = project::Project::load(&debugger.folder).unwrap();
    let executable = std::env::current_exe().unwrap();
    let quoted = executable.display().to_string().replace('\'', "'\\''");
    project.build.command = format!(
        "BLINKWRIGHT_TEST_PIPE_HOLDER=1 '{quoted}' --exact cancel_does_not_wait_for_detached_pipe_holders & wait"
    );
    project.save(&debugger.folder).unwrap();
    let (sender, receiver) = channel();
    debugger.client.request(&RunBuild {}, move |answer| {
        sender.send(answer).ok();
    });
    let wait = |name| {
        let start = Instant::now();
        while !debugger.folder.join(name).exists() {
            assert!(start.elapsed() < Duration::from_secs(4), "{name}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    wait("holding");
    debugger.call(CancelBuild { own_only: false });
    let report = receiver.recv_timeout(Duration::from_secs(2));
    fs::write(debugger.folder.join("release"), "").unwrap();
    wait("released");
    let report = report.unwrap().unwrap();
    assert!(report.cancelled && !report.success);
    assert!(
        debugger
            .fails(WriteProgram {})
            .contains("last build failed")
    );
    project.build.command = "echo recovered".into();
    project.save(&debugger.folder).unwrap();
    assert!(debugger.call(RunBuild {}).success);
}

/// All on the emulated chip. Real ones have no function that could write.
#[test]
fn writes_an_external_flash_only_with_a_fitting_loader() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    let (client, folder) = (&debugger.client, &debugger.folder);
    // The bytes 1 to 4 at 0x90000000, and one at 0x90020000.
    let picture =
        ":0200000490006A\n:0400000001020304F2\n:020000049002 68\n:0100000005FA\n:00000001FF\n";
    fs::write(folder.join("picture.hex"), picture.replace(' ', "")).unwrap();
    let loader = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../firmware/loader/SIMULATED_STM32F407.stldr");
    for name in ["own.stldr", "BOARD_STM32F723E-DISCO.stldr"] {
        fs::copy(&loader, folder.join(name)).unwrap();
    }
    let choose = |loader: &str| {
        let old = project::Project::load(folder).unwrap();
        let mut new = old.clone();
        new.build.extra = vec!["picture.hex".into()];
        new.target.flash_loader = loader.into();
        new.save(folder).unwrap();
        client.call(&Connect { program: true })
    };
    let refused = |loader: &str, why: &str| {
        let error = choose(loader).unwrap_err().message;
        assert!(error.contains(why), "{error}");
    };
    refused("", "5 bytes of the program belong to 0x90000000");
    refused("NOTHING_STM32F407", "was not found");
    refused("BOARD_STM32F723E-DISCO.stldr", "another family");

    choose("own.stldr").unwrap();
    let read = |address: &str| {
        let request = ReadMemory {
            address: address.into(),
            length: 4,
        };
        client.call(&request).unwrap().data
    };
    assert_eq!(read("0x90000000"), [1, 2, 3, 4]);
    assert_eq!(read("0x90020000"), [5, 0xFF, 0xFF, 0xFF]);
    assert_eq!(read("0x90010000"), [0xFF; 4]);
}

#[test]
fn changes_option_bytes_only_after_a_confirmed_plan() {
    let Some(debugger) = Debugger::new() else {
        return;
    };
    if tools::option_byte_file(0x413).is_none() {
        eprintln!("skipped: STM32CubeProgrammer is missing");
        return;
    }
    let client = &debugger.client;
    client.call(&Connect { program: true }).unwrap();
    let value = |bytes: &OptionBytes, name: &str| {
        let mut all = bytes.groups.iter().flat_map(|group| &group.options);
        all.find(|option| option.name == name).unwrap().value
    };
    let change = |name: &str, value| {
        vec![OptionChange {
            name: name.into(),
            value,
        }]
    };
    let set = |changes: &[OptionChange], confirm: &str, erase| {
        client.call(&SetOptionBytes {
            changes: changes.to_vec(),
            confirm: confirm.into(),
            erase,
        })
    };
    let plan = |changes: &[OptionChange]| {
        client.call(&PlanOptionBytes {
            changes: changes.to_vec(),
        })
    };
    let read = || client.call(&GetOptionBytes {}).unwrap();
    let new = read();

    let level = change("BOR_LEV", 0);
    let first = plan(&level).unwrap();
    assert!(set(&level, "", false).is_err());
    assert!(set(&change("BOR_LEV", 1), &first.confirm, false).is_err());
    assert!(plan(&change("RDP", 0xCC)).is_err());
    assert_eq!(read(), new, "a plan and refused changes leave everything");

    assert_eq!(
        value(&set(&level, &first.confirm, false).unwrap(), "BOR_LEV"),
        0
    );
    let back = plan(&first.back).unwrap();
    assert_eq!(set(&first.back, &back.confirm, false).unwrap(), new);

    let flash = || {
        client.call(&ReadMemory {
            address: "0x08000000".into(),
            length: 4,
        })
    };
    let program = flash().unwrap();
    let protect = change("RDP", 0xBB);
    let confirm = plan(&protect).unwrap().confirm;
    set(&protect, &confirm, false).unwrap();
    assert!(flash().is_err());
    let open = change("RDP", 0xAA);
    let last = plan(&open).unwrap();
    assert!(last.erases);
    assert!(set(&open, &last.confirm, false).is_err());
    assert_eq!(set(&open, &last.confirm, true).unwrap(), new);
    assert_ne!(flash().unwrap(), program);
}

/// The heap at each of the three stops of `heap.c`.
fn heaps(output: &str, options: &[&str]) -> Option<[Heap; 3]> {
    let program = compile_as("heap", output, options)?;
    let mut debugger = Debugger::open("demo", program.to_str().unwrap(), "STM32F407VG")?;
    debugger.sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    debugger.start();
    debugger.set("heap.c", &[debugger.line("heap.c", "stop here")]);
    let found = [(); 3].map(|()| {
        debugger.call(Run {});
        assert_eq!(debugger.stop().reason, Reason::Breakpoint);
        let mut heaps = debugger.call(GetHeap {}).heaps;
        assert_eq!(heaps.len(), 1, "{output}: {heaps:?}");
        heaps.remove(0)
    });
    fs::remove_file(program).ok();
    Some(found)
}

/// Owners of the used blocks, with the size that the program wanted at least.
fn check_heap([empty, filled, damaged]: &[Heap; 3], name: &str) {
    assert_eq!(filled.name, name);
    assert_eq!(empty.used, 0, "{empty:?}");
    assert_eq!(filled.problem, None, "{filled:?}");
    assert_eq!(filled.used + filled.free, filled.size, "{filled:?}");
    let used = filled.blocks.iter().filter(|block| block.used);
    let owners: Vec<_> = used.clone().map(|block| block.owner.as_deref()).collect();
    assert_eq!(owners, [Some("first"), Some("third")], "{filled:?}");
    for (block, wanted) in used.zip([100, 40]) {
        assert!((wanted..wanted + 24).contains(&block.size), "{block:?}");
    }
    assert!(filled.largest_free >= 200, "{filled:?}");
    let Some(HeapProblem::Damaged { before, .. }) = damaged.problem else {
        panic!("not damaged: {damaged:?}");
    };
    assert_eq!(before, Some(filled.blocks[0].address));
}

#[test]
fn shows_the_heap_of_the_c_library() {
    let nano = ["--specs=nano.specs", "--specs=nosys.specs"];
    for (name, options) in [("newlib-nano", &nano[..]), ("newlib", &nano[1..])] {
        let Some(heaps) = heaps(name, options) else {
            return;
        };
        check_heap(&heaps, name);
        assert!(heaps[1].grows);
    }
}

#[test]
fn shows_the_heaps_of_freertos() {
    let firmware = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/freertos");
    let kernel = firmware.join("build/_deps/kernel-src");
    if !kernel.is_dir() {
        eprintln!("skipped: firmware/freertos was not built");
        return;
    }
    let include = |path: PathBuf| format!("-I{}", path.display());
    let folders = [
        include(firmware.join("src")),
        include(kernel.join("include")),
        include(kernel.join("portable/GCC/ARM_CM4F")),
    ];
    let run = |number: u32, more: &[&str]| {
        let source = kernel.join(format!("portable/MemMang/heap_{number}.c"));
        let mut options = vec![
            "--specs=nosys.specs",
            "-mfpu=fpv4-sp-d16",
            "-mfloat-abi=hard",
        ];
        options.extend(["-DFREERTOS", source.to_str().unwrap()]);
        options.extend(folders.iter().map(String::as_str));
        options.extend(more);
        heaps(&format!("freertos-{number}"), &options)
    };
    let Some(heaps) = run(4, &[]) else {
        return;
    };
    check_heap(&heaps, "FreeRTOS heap_4");
    let [_, filled, _] = &heaps;
    assert_eq!((filled.taken, filled.given_back), (Some(3), Some(1)));
    // The second block was still there at the worst time.
    assert!(filled.lowest_free.unwrap() < filled.free);
    // Pointers in the heap can be mixed with a number.
    let protected = run(4, &["-DconfigENABLE_HEAP_PROTECTOR=1", "-DPROTECTED"]);
    check_heap(&protected.unwrap(), "FreeRTOS heap_4");
    check_heap(&run(2, &[]).unwrap(), "FreeRTOS heap_2");
    let places = run(5, &["-DREGIONS"]).unwrap();
    check_heap(&places, "FreeRTOS heap_5");
    // Both places, without the ends that the heap keeps for itself.
    assert!((4900..5000).contains(&places[1].size), "{:?}", places[1]);

    let [empty, filled, _] = run(1, &["-DKEEPS"]).unwrap();
    assert_eq!((empty.used, filled.name.as_str()), (0, "FreeRTOS heap_1"));
    assert!((340..380).contains(&filled.used), "{filled:?}");
}

/// The program puts the threads and objects of ThreadX in all their states.
#[test]
fn shows_threads_and_objects_of_threadx() {
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/threadx/build");
    if !program.join("threads.elf").is_file() {
        eprintln!("skipped: firmware/threadx is not built");
        return;
    }
    let Some(debugger) = Debugger::open("threadx", "threads.elf", "STM32F407VG") else {
        return;
    };
    debugger.start();
    debugger.call(Run {});
    thread::sleep(Duration::from_secs(1));
    let threads = debugger.pause_with(&[
        ("blinker", ThreadState::Sleeping),
        ("worker", ThreadState::Waiting),
    ]);
    assert_eq!(threads.system, "ThreadX");
    let state = |name: &str| {
        let mut all = threads.threads.iter();
        all.find(|one| one.name == name).unwrap().state
    };
    assert_eq!(state("parked"), ThreadState::Suspended);
    assert_eq!(state("ended"), ThreadState::Ended);
    let spinner = threads.threads.iter().find(|one| one.name == "spinner");
    let spinner = spinner.unwrap();
    assert_eq!(spinner.priority, 20);
    let stack = spinner.stack.unwrap();
    assert_eq!(stack.size, 768);
    assert!(stack.highest.is_some_and(|most| most > 0 && most < 768));

    let objects = debugger.call(GetObjects {}).objects;
    let object = |name: &str| {
        let mut all = objects.iter();
        all.find(|one| one.name.as_deref() == Some(name)).unwrap()
    };
    let waiting = |name: &str| -> Vec<&str> {
        let all = object(name).waiting.iter();
        all.map(|one| one.name.as_str()).collect()
    };
    assert_eq!(object("ready").count, Some(3));
    assert_eq!(object("lock").owner.as_deref(), Some("parked"));
    assert_eq!(object("lock").count, Some(2));
    assert_eq!(waiting("lock"), ["waiter"]);
    assert_eq!(object("signals").bits, Some(5));
    assert_eq!(waiting("signals"), ["listener"]);
    assert_eq!(waiting("numbers"), ["worker"]);
    assert_eq!(object("blocks").count, Some(1));
    assert!(object("beat").timer.is_some() && object("once").timer.is_some());
}

/// Built for the emulated board `mps2/an386`, as `firmware/zephyr` says.
#[test]
fn shows_threads_and_objects_of_zephyr() {
    let build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/zephyr/build");
    if !build.join("zephyr/zephyr.elf").is_file() {
        eprintln!("skipped: firmware/zephyr is not built");
        return;
    }
    let Some(debugger) = Debugger::open("zephyr", "zephyr/zephyr.elf", "AN386") else {
        return;
    };
    debugger.call(Connect { program: true });
    // The first line of `main` is a function of the system without a call.
    while debugger.stop().reason != Reason::Start {}
    debugger.call(Run {});
    thread::sleep(Duration::from_secs(1));
    let threads = debugger.pause_with(&[
        ("blinker_id", ThreadState::Sleeping),
        ("worker_id", ThreadState::Waiting),
    ]);
    assert_eq!(threads.system, "Zephyr");
    let thread = |name: &str| {
        let mut all = threads.threads.iter();
        all.find(|one| one.name == name).unwrap()
    };
    assert_eq!(thread("parked_id").state, ThreadState::Suspended);
    assert_eq!(thread("main").priority, 9);
    let stack = thread("worker_id").stack.unwrap();
    assert_eq!(stack.size, 768);
    assert!(stack.highest.is_some_and(|most| most > 0 && most < 768));

    let objects = debugger.call(GetObjects {}).objects;
    let object = |name: &str| {
        let mut all = objects.iter();
        all.find(|one| one.name.as_deref() == Some(name)).unwrap()
    };
    assert_eq!(object("ready").count, Some(2));
    assert_eq!(object("bus.lock").owner.as_deref(), Some("parked_id"));
    assert_eq!(object("bus.lock").waiting[0].name, "waiter_id");
    assert_eq!(object("queue").waiting[0].name, "worker_id");
    assert_eq!(object("signals").bits, Some(5));
    assert!(object("beat").timer.is_some());
}
