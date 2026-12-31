//! Uses the real program on the emulated chip, as a script would.

mod common;

use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead as _, BufReader, Write as _},
    net::TcpListener,
    process::Stdio,
};

use common::{Project, line_with};

/// What `test-board` cannot try with the emulated chip and the demo. The others
/// must pass.
const NOT_EMULATED: [&str; 19] = [
    "accesses",
    "attach",
    "find-target",
    "attach-memory",
    "cores",
    "live-pace",
    "many-breakpoints",
    "options",
    "origin",
    "restart",
    "semihosting",
    "serial-reset",
    "start-breakpoint",
    "start-memory",
    "stop",
    "swo",
    "swo-left",
    "threads",
    "timeline",
];

#[test]
fn tests_a_board() {
    let Some(project) = Project::new("board") else {
        return;
    };
    let (source, line) = line_with("motor_step(&motor");
    let place = format!("{}:{line}", source.display());
    project.text(&["break", "add", &place]);
    let json = project.text(&["test-board", "--no-build", "--json"]);
    let result: serde_json::Value = serde_json::from_str(&json).unwrap();
    let skipped = result["skipped"].as_object().unwrap().keys();
    // Without ST's files these are skipped too.
    let skipped = skipped.filter(|name| !name.starts_with("peripheral"));
    let skipped: BTreeSet<_> = skipped.map(String::as_str).collect();
    assert_eq!(skipped, BTreeSet::from(NOT_EMULATED), "{json}");
    assert!(result["failed"].is_null(), "{json}");
    // The breakpoints of the user are there again.
    assert!(project.text(&["break", "list"]).contains(&place));
    // With breakpoints, the engine would wait longer for another command.
    project.text(&["break", "clear"]);
}

#[test]
fn debugs_from_the_command_line() {
    let Some(project) = Project::new("cli") else {
        return;
    };

    // Each command is a process of its own, and the engine keeps the session.
    let (source, line) = line_with("motor_step(&motor");
    let place = format!("{}:{line}", source.display());
    assert!(project.text(&["break", "add", &place]).contains("ready"));
    assert!(
        project
            .text(&["debug", "--no-build"])
            .contains("Ready to run in main")
    );
    assert!(project.text(&["run", "--wait"]).contains(&place));
    assert!(project.text(&["stack"]).contains("Reset_Handler"));
    assert_eq!(
        project.text(&["set", "ticks_ms", "777"]),
        "ticks_ms = 777\n"
    );
    let json = project.text(&["get", "ticks_ms", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json[0]["number"], 777.0);

    let set = project.text(&["break", "add", &place, "--if", "now > 800", "--skip", "2"]);
    assert!(set.contains("ready, if now > 800, passes 2 times"), "{set}");
    project.text(&["break", "data", "ticks_ms", "--if", "ticks_ms == 790"]);
    let stop = project.text(&["run", "--wait"]);
    assert!(stop.contains("ticks_ms changed from 789 to 790"), "{stop}");
    let left = project.text(&["break", "remove", "ticks_ms"]);
    assert!(!left.contains("ticks_ms"), "{left}");
    project.text(&["break", "add", &place, "--print", "now is {now}"]);
    project.text(&["run"]);
    let log = project.text(&["log", "--seconds", "0.3"]);
    assert!(log.contains(" now is "), "{log}");

    project.text(&["break", "clear"]);
    project.text(&["halt"]);
    let code = project.text(&["assembly", "main"]);
    assert!(
        code.contains("board_init();") && code.contains("bl "),
        "{code}"
    );
    project.text(&["stack", "--measure"]);
    let compared = project.text(&["memory", "compare"]);
    assert!(compared.contains("bytes are equal"), "{compared}");
    let found = project.text(&["memory", "find", "&ticks_ms", "64", "00"]);
    assert!(found.starts_with("0x200"), "{found}");
    // The emulated chip has 128 KiB of RAM, which end inside of a block.
    let end = project.run(&["memory", "find", "0x2001fff8", "65536", "00"]);
    let words = String::from_utf8_lossy(&end.stderr).into_owned();
    assert!(words.contains("ends at 0x20020000"), "{words}");
    saves_memory(&project);
    project.text(&["run"]);
    let stack = project.text(&["stack", "--use"]);
    assert!(stack.contains("since the measurement"), "{stack}");
    let table = project.text(&["watch", "ticks_ms", "--rate", "50", "--seconds", "0.5"]);
    let mut lines = table.lines();
    assert_eq!(lines.next(), Some("time,ticks_ms"));
    let values: Vec<f64> = lines
        .map(|line| line.split_once(',').unwrap().1.parse().unwrap())
        .collect();
    assert!(values.len() > 5 && values.is_sorted(), "{table}");

    let wrong = project.run(&["get", "nothing"]);
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("no variable"));
}

/// Into a file, and into what takes the bytes as they come.
fn saves_memory(project: &Project) {
    let (start, length) = ("0x20000000", "70001");
    let file = project.0.join("memory.bin");
    let save = ["memory", "read", start, length, "--output"];
    let to = |place: &str| project.run(&[&save[..], &[place]].concat());
    assert!(to(file.to_str().unwrap()).status.success());
    let saved = fs::read(&file).unwrap();
    assert_eq!(saved.len(), 70001);
    if cfg!(windows) {
        let nothing = to("NUL");
        assert!(nothing.status.success() && nothing.stdout.is_empty());
    } else {
        assert!(to("/dev/null").status.success());
        let piped = to("/dev/stdout");
        assert!(piped.status.success() && piped.stdout == saved);
    }
    let folder = to(project.0.to_str().unwrap());
    let words = String::from_utf8_lossy(&folder.stderr).into_owned();
    assert!(words.contains("Choose a regular file"), "{words}");
}

#[cfg(unix)]
#[test]
fn discovery_does_not_block_the_engine() {
    use std::{
        fs,
        os::unix::fs::PermissionsExt as _,
        process::Stdio,
        time::{Duration, Instant},
    };

    let Some(project) = Project::new("west") else {
        return;
    };
    for folder in [".west", "zephyr", ".venv/bin"] {
        fs::create_dir_all(project.0.join(folder)).unwrap();
    }
    fs::write(project.0.join(".west/config"), "").unwrap();
    fs::write(project.0.join("zephyr/VERSION"), "").unwrap();
    let west = project.0.join(".venv/bin/west");
    fs::write(
        &west,
        r#"#!/bin/sh
touch started
i=0
while test ! -f resume; do
    i=$((i + 1))
    test "$i" -lt 100 || exit 1
    sleep 0.1
done
echo 'testboard|A test board|cpu'
"#,
    )
    .unwrap();
    fs::set_permissions(&west, fs::Permissions::from_mode(0o700)).unwrap();
    let mut listing = project
        .command()
        .env("ZEPHYR_TOOLCHAIN_VARIANT", "gnuarmemb")
        .arg("boards")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while !project.0.join("started").exists() {
        assert!(listing.try_wait().unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(20));
    }
    project.text(&["status"]);
    let second = project
        .command()
        .env("ZEPHYR_TOOLCHAIN_VARIANT", "gnuarmemb")
        .arg("boards")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    fs::write(project.0.join("resume"), "").unwrap();
    let output = listing.wait_with_output().unwrap();
    // The second request waits for a search of its own.
    let second = second.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&second.stdout).contains("testboard"));
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("testboard"));
    assert!(project.text(&["boards"]).contains("testboard"));
}

// A project of Keil that GCC builds after an import.
const MAIN: &str = "int start = 41;\nint empty;\n\
    void SystemInit(void) {}\n\
    __weak void done(void) { for (;;) {} }\n\
    int main(void) {\n    float half = start * 0.5f;\n    empty = (int)(half * 2) + 1;\n    done();\n}\n";

const KEIL: &str = r#"<Project><Targets><Target><TargetName>Flash</TargetName>
<Device>STM32F407VG</Device><RvdsVP>2</RvdsVP>
<Cpu>IRAM(0x20000000-0x2001FFFF) IROM(0x8000000-0x80FFFFF) CPUTYPE("Cortex-M4") FPU2</Cpu>
<Groups><Group><Files><File><FilePath>..\main.c</FilePath></File>
<File><FilePath>startup.s</FilePath></File></Files></Group></Groups></Target></Targets></Project>"#;

#[test]
fn a_project_of_keil_is_built_and_runs() {
    let Some(project) = Project::new("keil") else {
        return;
    };
    let missing = |tool| tools::find(tool, None).is_none();
    if missing(tools::Tool::Compiler) || missing(tools::Tool::Cmake) || missing(tools::Tool::Ninja)
    {
        eprintln!("skipped: the compiler, CMake or Ninja is missing");
        return;
    }
    let vectors = format!(
        "__Vectors DCD __initial_sp\n DCD Reset_Handler\n{}__Vectors_End\n IMPORT SystemInit\n",
        " DCD 0\n".repeat(14)
    );
    fs::create_dir(project.0.join("MDK")).unwrap();
    fs::write(project.0.join("MDK/a.uvprojx"), KEIL).unwrap();
    fs::write(project.0.join("MDK/startup.s"), vectors).unwrap();
    fs::write(project.0.join("main.c"), MAIN).unwrap();
    let mut file = project::Project::load(&project.0).unwrap();
    file.build.program.clear();
    file.save(&project.0).unwrap();

    let said = project.text(&["import", "--write"]);
    assert!(said.contains("gcc/startup.c"), "{said}");
    project.text(&["build"]);
    let place = format!("{}:8", project.0.join("main.c").display());
    project.text(&["break", "add", &place]);
    project.text(&["debug", "--no-build"]);
    project.text(&["run", "--wait"]);
    // The variable has its value, the other one was cleared, and the
    // floating-point unit is on.
    assert_eq!(project.text(&["get", "start"]), "start = 41\n");
    assert_eq!(project.text(&["get", "empty"]), "empty = 42\n");
}

#[test]
fn a_script_never_waits_for_ever() {
    let Some(project) = Project::new("waits") else {
        return;
    };
    project.text(&["debug", "--no-build"]);
    let begin = std::time::Instant::now();
    let waited = project.run(&["run", "--wait", "--seconds", "0.5"]);
    assert!(!waited.status.success() && begin.elapsed().as_secs() < 20);
    let why = String::from_utf8_lossy(&waited.stderr);
    assert!(why.contains("did not stop in this time"), "{why}");
    let sent = project.run(&["log", "--send", "hello", "--seconds", "0.1"]);
    assert!(!sent.status.success(), "the demo has no RTT input");
    let closed = project.text(&["serial", "--close"]);
    assert_eq!(closed, "Closed\n");
}

/// They ended without a word and with success, like a complete recording.
#[test]
fn who_listens_hears_that_another_command_ends_the_connection() {
    let Some(project) = Project::new("listens") else {
        return;
    };
    let (source, line) = line_with("motor_step(&motor");
    let place = format!("{}:{line}", source.display());
    for listens in [&["watch", "ticks_ms"][..], &["log"]] {
        project.text(&["debug", "--no-build"]);
        project.text(&["break", "add", &place, "--print", "now {now}"]);
        project.text(&["run"]);
        let mut command = project.command();
        command.args(listens).args(["--seconds", "50"]);
        let command = command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut process = command.spawn().unwrap();
        let mut output = BufReader::new(process.stdout.take().unwrap()).lines();
        // The first line of `watch` has only the names.
        for _ in 0..2 {
            output.next().unwrap().unwrap();
        }
        project.text(&["detach"]);
        output.for_each(drop);
        let end = process.wait_with_output().unwrap();
        let why = String::from_utf8_lossy(&end.stderr);
        assert!(!end.status.success(), "{listens:?}: {why}");
        assert!(
            why.contains("the connection to the chip has ended"),
            "{why}"
        );
    }
}

/// It waited for ever and said nothing.
#[test]
fn who_reads_the_serial_port_hears_that_another_command_closes_it() {
    let Some(project) = Project::new("port") else {
        return;
    };
    let device = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = format!("socket://{}", device.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for stream in device.incoming() {
            let mut stream = stream.unwrap();
            stream.write_all(b"hello\n").unwrap();
            open.push(stream);
        }
    });
    let mut command = project.command();
    command.args(["serial", "--port", &port, "--seconds", "50"]);
    command.stdin(Stdio::null());
    let command = command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut process = command.spawn().unwrap();
    let mut output = BufReader::new(process.stdout.take().unwrap()).lines();
    let mut errors = BufReader::new(process.stderr.take().unwrap()).lines();
    assert_eq!(output.next().unwrap().unwrap(), "hello");
    project.text(&["serial", "--close"]);
    let told = errors.next().unwrap().unwrap();
    assert!(told.contains("The serial port was closed"), "{told}");
    // Whoever opens it again brings the text back.
    project.text(&["serial", "--port", &port, "--seconds", "0.5"]);
    assert_eq!(output.next().unwrap().unwrap(), "hello");
    process.kill().unwrap();
    process.wait().unwrap();
}

#[test]
fn a_line_without_code_gets_no_breakpoint() {
    let Some(project) = Project::new("lost") else {
        return;
    };
    project.text(&["debug", "--no-build"]);
    let (source, line) = line_with("motor_step(&motor");
    let place = |line: usize| format!("{}:{line}", source.display());
    // The first line is a comment, and far from any statement.
    let refused = project.run(&["break", "add", &place(1), &place(line), "--json"]);
    assert!(!refused.status.success());
    let output = String::from_utf8(refused.stdout).unwrap();
    let answer: serde_json::Value = serde_json::from_str(&output).expect("one JSON document");
    let why = answer["error"].as_str().unwrap();
    assert!(why.contains("The other breakpoints are set"), "{why}");
    let list = project.text(&["break", "list", "--json"]);
    let list: serde_json::Value = serde_json::from_str(&list).unwrap();
    let lines = list["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "{list}");
    assert_eq!(lines[0]["line"], line);
}
