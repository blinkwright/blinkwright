//! Talks to `blinkwright mcp` as the program of an AI assistant does.

mod common;

use std::{
    io::{BufRead as _, BufReader, Lines, Write as _},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    time::{Duration, Instant},
};

use common::{Project, line_with};
use serde_json::{Value, json};

struct Assistant {
    process: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    next: u32,
}

impl Assistant {
    fn new(project: &Project, level: &str) -> Self {
        let mut command = project.command();
        command.args(["mcp", "--allow", level]);
        let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut process = command.spawn().unwrap();
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap()).lines();
        Self {
            process,
            input,
            output,
            next: 0,
        }
    }

    fn send(&mut self, name: &str, arguments: Value) -> u32 {
        self.next += 1;
        let request = json!({
            "jsonrpc": "2.0",
            "id": self.next,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments,
                "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" },
            },
        });
        writeln!(self.input, "{request}").unwrap();
        self.next
    }

    /// Reads the log until the breakpoint has printed so many lines.
    fn printed(&mut self, count: usize) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut lines: Vec<String> = Vec::new();
        while lines.iter().filter(|line| line.starts_with("now ")).count() < count {
            assert!(Instant::now() < end, "{lines:?}");
            let log = self.call("read_log", json!({ "seconds": 0.2 }));
            let new = log["lines"].as_array().unwrap().iter();
            lines.extend(new.map(|line| line.as_str().unwrap().to_owned()));
        }
        lines
    }

    /// The text of the result, and whether it is an error.
    fn receive(&mut self, id: u32) -> (String, bool) {
        let answer = self.output.next().unwrap().unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], id);
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        (text.to_owned(), result["isError"] == true)
    }

    #[track_caller]
    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let id = self.send(name, arguments);
        let (text, failed) = self.receive(id);
        assert!(!failed, "{name}: {text}");
        serde_json::from_str(&text).unwrap()
    }

    #[track_caller]
    fn fails(&mut self, name: &str, arguments: Value) -> String {
        let id = self.send(name, arguments);
        let (text, failed) = self.receive(id);
        assert!(failed, "{name}: {text}");
        text
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.process.kill().ok();
        self.process.wait().ok();
    }
}

#[test]
fn an_assistant_debugs_the_program() {
    let Some(project) = Project::new("mcp") else {
        return;
    };
    let mut assistant = Assistant::new(&project, "modify");
    let status = assistant.call("status", json!({}));
    assert_eq!(status["state"]["state"], "disconnected", "{status}");
    let state = assistant.call("program_chip", json!({}));
    assert_eq!(state["function"], "main", "{state}");

    // Stops by a rule, and looks around.
    let (file, line) = line_with("motor_step(&motor");
    let place = json!({ "file": file, "line": line, "condition": "now > 20" });
    let set = assistant.call("set_breakpoint", place.clone());
    assert_eq!(set["state"]["state"], "ready", "{set}");
    let run = json!({ "action": "run", "seconds": 10 });
    let state = assistant.call("control_program", run.clone());
    assert_eq!(state["reason"], "breakpoint", "{state}");
    let stack = assistant.call("read_stack", json!({}));
    let locals = stack[0]["locals"].as_array().unwrap();
    assert!(
        locals.iter().any(|local| local["expression"] == "now"),
        "{stack}"
    );
    let values = json!({ "expressions": ["motor", "nothing"] });
    let values = assistant.call("read_variables", values);
    assert!(
        !values[0]["members"].as_array().unwrap().is_empty(),
        "{values}"
    );
    assert!(
        values[1]["error"].as_str().unwrap().contains("nothing"),
        "{values}"
    );
    let registers = assistant.call("read_registers", json!({}));
    assert!(registers["pc"].as_str().unwrap().starts_with("0x080"));
    let state = assistant.call("control_program", json!({ "action": "step_over" }));
    assert_eq!(state["reason"], "step", "{state}");
    assistant.call("remove_breakpoint", json!({ "file": file, "line": line }));

    // Finds who writes a variable.
    let watch = json!({ "expression": "ticks_ms", "condition": "ticks_ms == 60" });
    assistant.call("stop_at_variable", watch);
    let state = assistant.call("control_program", run);
    let why = state["explanation"][0].as_str().unwrap();
    assert!(why.contains("from 59 to 60"), "{state}");
    let left = assistant.call("remove_breakpoint", json!({ "expression": "ticks_ms" }));
    let slots = json!({
        "lines_used": 0, "lines": 5, "variables_used": 0, "variables": 4,
    });
    assert_eq!(
        left,
        json!({ "lines": [], "variables": [], "slots": slots })
    );

    // Memory and variables.
    let write = json!({ "expression": "ticks_ms", "value": "0x1234" });
    let written = assistant.call("write_variable", write);
    assert_eq!(written["value"], "4660");
    let memory = json!({ "address": "&ticks_ms", "length": 4 });
    let memory = assistant.call("read_memory", memory);
    assert_eq!(memory["data"].as_str().unwrap().to_lowercase(), "34120000");
    let place = json!({ "address": "&motor", "length": 16 });
    let named = assistant.call("read_memory_as_variables", place);
    let first = &named["variables"][0];
    assert!(
        first["name"].as_str().unwrap().starts_with("motor."),
        "{named}"
    );

    let place = json!({ "place": "motor_step" });
    let code = assistant.call("read_assembly", place);
    assert!(code["code"].as_array().unwrap().len() > 20, "{code}");
    assistant.call("measure_stack", json!({}));
    let stack = assistant.call("read_stack_use", json!({}));
    assert!(stack["highest_use"].as_u64().unwrap() > 0, "{stack}");
    let flash = assistant.call("compare_flash", json!({}));
    assert_eq!(flash["number_of_differences"], 0, "{flash}");
    let search = json!({ "address": "&ticks_ms", "length": 4, "data": "3412" });
    let found = assistant.call("find_in_memory", search);
    assert_eq!(found["found"].as_array().unwrap().len(), 1, "{found}");

    // The data register of USART2 must keep what it has.
    for (tool, arguments) in [
        ("read_memory", json!({ "address": "0x40004400" })),
        (
            "read_variables",
            json!({ "expressions": ["*(unsigned int *)0x40004404"] }),
        ),
    ] {
        let error = assistant.fails(tool, arguments);
        assert!(error.contains("can disturb the program"), "{tool}: {error}");
    }

    // The running program.
    let log = json!({ "file": file, "line": line, "message": "now {now}", "skip": 1 });
    assistant.call("set_breakpoint", log);
    assistant.call("control_program", json!({ "action": "run" }));
    let lines = assistant.printed(3);
    assert_eq!(lines[0], "motor control started", "{lines:?}");
    // The chip goes on while the breakpoint prints, so a slow computer misses
    // some numbers. `ticks_ms` was set to 4660 above.
    let numbers = lines.iter().filter_map(|line| line.strip_prefix("now "));
    let numbers: Vec<u32> = numbers.map(|number| number.parse().unwrap()).collect();
    assert!(numbers[0] > 4660, "{lines:?}");
    assert!(numbers.is_sorted_by(|a, b| a < b), "{lines:?}");
    assistant.call("remove_breakpoint", json!({ "file": file, "line": line }));
    let recording = json!({ "expressions": ["ticks_ms"], "seconds": 0.5 });
    let recording = assistant.call("record_variables", recording);
    assert!(
        recording["variables"][0]["changes"].as_u64().unwrap() > 0,
        "{recording}"
    );
    let error = assistant.fails("read_registers", json!({}));
    assert!(error.contains("halt it"), "{error}");

    // Interrupt a recording and immediately request fresh samples.
    let begin = Instant::now();
    let id = assistant.send(
        "record_variables",
        json!({"expressions":["ticks_ms"], "seconds":30}),
    );
    std::thread::sleep(Duration::from_millis(150));
    let cancel = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": id },
    });
    writeln!(assistant.input, "{cancel}").unwrap();
    let fresh = assistant.call(
        "record_variables",
        json!({"expressions":["ticks_ms"], "seconds":0.3}),
    );
    assert!(fresh["samples"].as_u64().unwrap() > 0, "{fresh}");
    assert!(begin.elapsed() < Duration::from_secs(10));

    // A long wait ends when the assistant does not want it any more.
    let begin = Instant::now();
    assistant.send("read_log", json!({ "seconds": 30 }));
    let cancel = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": assistant.next },
    });
    writeln!(assistant.input, "{cancel}").unwrap();
    assistant.call("status", json!({}));
    assert!(begin.elapsed() < Duration::from_secs(10));

    // The command line sees the same session, and another assistant may
    // only look.
    let json = project.text(&["get", "ticks_ms", "--json"]);
    assert!(json.contains("ticks_ms"), "{json}");
    let mut reader = Assistant::new(&project, "observe");
    reader.call("read_variables", json!({ "expressions": ["ticks_ms"] }));
    let error = reader.fails("control_program", json!({ "action": "halt" }));
    assert!(error.contains("--allow control"), "{error}");
}

#[test]
#[cfg(unix)]
fn explicit_and_automatic_cancellation_stop_the_right_build() {
    let Some(project) = Project::new("cancel-assistant") else {
        return;
    };
    let mut config = project::Project::load(&project.0).unwrap();
    config.build.command = "touch building; sleep 20".into();
    config.save(&project.0).unwrap();
    let started = || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let marker = project.0.join("building");
        while !marker.is_file() {
            assert!(Instant::now() < deadline, "no compiler started");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_file(marker).unwrap();
    };
    let mut assistant = Assistant::new(&project, "control");
    let build = project
        .command()
        .args(["build", "--json"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    started();
    let id = assistant.send("cancel_build", json!({}));
    let (_, failed) = assistant.receive(id);
    assert!(!failed);
    let output = build.wait_with_output().unwrap();
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["cancelled"], true);
    let id = assistant.send("build_project", json!({}));
    started();
    let cancel =
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}});
    writeln!(assistant.input, "{cancel}").unwrap();
    // The following request is handled after the cancellation on this connection.
    let next = assistant.send("status", json!({}));
    assert!(!assistant.receive(next).1);
    config.build.command = "echo ready".into();
    config.save(&project.0).unwrap();
    let deadline = Instant::now() + Duration::from_secs(4);
    while !project.run(&["build"]).status.success() {
        assert!(Instant::now() < deadline, "cancelled job still running");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Its breakpoints would stop the program of whoever comes next.
#[test]
fn an_assistant_takes_its_breakpoints_along() {
    let Some(project) = Project::new("leaves") else {
        return;
    };
    let (file, line) = line_with("motor_step(&motor");
    let own = format!("{}:{}", file.display(), line + 1);
    project.text(&["break", "add", &own]);
    let mut assistant = Assistant::new(&project, "modify");
    assistant.call("program_chip", json!({}));
    assistant.call("set_breakpoint", json!({ "file": file, "line": line }));
    assistant.call("stop_at_variable", json!({ "expression": "ticks_ms" }));
    let list = project.text(&["break", "list"]);
    assert!(
        list.contains("ticks_ms") && list.contains("2 of 5 places"),
        "{list}"
    );
    // Killed, so it cannot clean up by itself.
    drop(assistant);
    let start = Instant::now();
    loop {
        let list = project.text(&["break", "list"]);
        if list.contains("1 of 5 places") {
            assert!(list.contains(&own) && !list.contains("ticks_ms"), "{list}");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{list}");
        std::thread::sleep(Duration::from_millis(20));
    }
    project.text(&["break", "clear"]);
}

#[test]
fn everybody_sees_who_halted_the_program() {
    let Some(project) = Project::new("who") else {
        return;
    };
    let mut assistant = Assistant::new(&project, "modify");
    let hello = json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "helper", "title": "Helper", "version": "1" },
        },
    });
    writeln!(assistant.input, "{hello}").unwrap();
    assistant.output.next().unwrap().unwrap();
    assistant.call("program_chip", json!({}));
    project.text(&["run"]);
    // The start waits for a clock that QEMU 10 does not have. A step in that
    // loop takes too long, so the program must be past it.
    let begin = Instant::now();
    while project.text(&["get", "ticks_ms"]) == "ticks_ms = 0\n" {
        assert!(
            begin.elapsed() < Duration::from_secs(30),
            "it does not start"
        );
    }
    let state = assistant.call("control_program", json!({ "action": "halt" }));
    assert_eq!(state["by"]["name"], "Helper", "{state}");
    let status = project.text(&["status"]);
    assert!(status.contains("Halted by Helper in "), "{status}");

    // To halt again changes nothing, so it is still the work of the other.
    project.text(&["halt"]);
    let status = project.text(&["status"]);
    assert!(status.contains("Halted by Helper in "), "{status}");

    project.text(&["set", "ticks_ms", "5"]);
    // Not a line: if the timer has halted here, a slow computer never leaves it,
    // because the time of the emulator goes on between two instructions.
    project.text(&["step", "instruction"]);
    let status = project.text(&["status"]);
    assert!(status.contains("Halted in "), "{status}");
    assert!(!project.run(&["set", "nothing", "5"]).status.success());
    let actions = assistant.call("recent_actions", json!({}));
    let told: Vec<_> = actions.as_array().unwrap().iter().collect();
    let told: Vec<_> = told
        .iter()
        .map(|action| {
            let part = |value: &Value| value.as_str().unwrap().to_owned();
            format!("{} {}", part(&action["by"]["name"]), part(&action["what"]))
        })
        .collect();
    assert_eq!(
        told,
        [
            "Helper wrote the program and started debugging",
            "the command line let the program run",
            "Helper halted the program",
            "the command line set ticks_ms to 5",
            "the command line stepped one instruction",
        ]
    );
    let text = project.text(&["actions"]);
    assert_eq!(text.lines().count(), 5, "{text}");

    // A breakpoint is reached by the program, not by somebody.
    let (file, line) = line_with("motor_step(&motor");
    let place = format!("{}:{line}", file.display());
    project.text(&["break", "add", &place]);
    let run = json!({ "action": "run", "seconds": 10 });
    let state = assistant.call("control_program", run);
    assert_eq!(state["reason"], "breakpoint", "{state}");
    assert!(state.get("by").is_none(), "{state}");
    // The engine of a project with breakpoints waits long for its clients.
    project.text(&["break", "clear"]);
}

#[test]
fn a_saved_state_is_there_for_everybody() {
    let Some(project) = Project::new("saved-state") else {
        return;
    };
    let mut assistant = Assistant::new(&project, "modify");
    assistant.call("program_chip", json!({}));
    assistant.call("control_program", json!({ "action": "halt" }));
    let before = assistant.call("read_registers", json!({}));
    for bad in ["../state", "/tmp/state", ""] {
        assistant.fails("save_state", json!({ "file": bad }));
    }
    assistant.call("save_state", json!({ "file": "a.bwstate" }));
    let other = project.0.join("b.bwstate");
    project.text(&["state", "save", other.to_str().unwrap()]);
    project.text(&["detach"]);

    let status = project.text(&[
        "state",
        "open",
        project.0.join("a.bwstate").to_str().unwrap(),
    ]);
    assert!(status.contains("Saved state a.bwstate"), "{status}");
    assert_eq!(assistant.call("read_registers", json!({})), before);
    let error = assistant.fails("control_program", json!({ "action": "run" }));
    assert!(error.contains("saved state"), "{error}");
    let state = assistant.call("open_state", json!({ "file": "b.bwstate" }));
    assert_eq!(state["connection"]["saved"], true, "{state}");
    assistant.call("disconnect", json!({}));
    assert!(project.text(&["status"]).contains("Not connected"));
}

impl Assistant {
    /// Begins as programs with the older protocol do. They can ask the user.
    fn older(project: &Project) -> Self {
        let mut assistant = Self::new(project, "modify");
        assistant.write(
            &json!({ "jsonrpc": "2.0", "id": "hello", "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "capabilities": { "elicitation": {} } } }),
        );
        assert_eq!(assistant.next_message()["id"], "hello");
        assistant
    }

    fn write(&mut self, message: &Value) {
        writeln!(self.input, "{message}").unwrap();
    }

    fn next_message(&mut self) -> Value {
        serde_json::from_str(&self.output.next().unwrap().unwrap()).unwrap()
    }

    /// Without the field of the newer protocol.
    fn send_older(&mut self, name: &str, arguments: Value) -> u32 {
        self.next += 1;
        let request = json!({ "jsonrpc": "2.0", "id": self.next, "method": "tools/call",
            "params": { "name": name, "arguments": arguments } });
        self.write(&request);
        self.next
    }

    /// The user reads the question and answers it.
    fn answers(&mut self, action: &str, says_yes: bool) -> String {
        let question = self.next_message();
        assert_eq!(question["method"], "elicitation/create", "{question}");
        let answer = json!({ "action": action, "content": { "confirm": says_yes } });
        self.write(&json!({ "jsonrpc": "2.0", "id": question["id"], "result": answer }));
        question["params"]["message"].as_str().unwrap().to_owned()
    }
}

/// `true` while the first bytes of the flash are those of the program.
fn has_program(project: &Project) -> bool {
    project.text(&["attach"]);
    let bytes = project.text(&["memory", "read", "0x08000000", "4", "--json"]);
    !bytes.to_lowercase().contains("ffffffff")
}

#[test]
fn only_the_user_lets_an_assistant_erase_the_chip() {
    let Some(project) = Project::new("erase") else {
        return;
    };
    let mut assistant = Assistant::older(&project);
    let id = assistant.send_older("program_chip", json!({}));
    assert!(!assistant.receive(id).1);
    for (action, says_yes) in [("decline", true), ("accept", false), ("cancel", false)] {
        let id = assistant.send_older("erase_chip", json!({}));
        let question = assistant.answers(action, says_yes);
        assert!(question.contains("STM32F407VG"), "{question}");
        let (text, failed) = assistant.receive(id);
        assert!(failed && text.contains("nothing was changed"), "{text}");
    }
    assert!(has_program(&project));
    let id = assistant.send_older("erase_chip", json!({}));
    assistant.answers("accept", true);
    let (text, failed) = assistant.receive(id);
    assert!(!failed, "{text}");

    // One that cannot ask gets the way for the user, and changes nothing.
    let mut other = Assistant::new(&project, "modify");
    let why = other.fails("erase_chip", json!({}));
    assert!(
        why.contains("Only the user") && why.contains("blinkwright erase"),
        "{why}"
    );
    let mut weaker = Assistant::new(&project, "control");
    let why = weaker.fails("erase_chip", json!({}));
    assert!(why.contains("--allow modify"), "{why}");
}

#[test]
fn a_question_of_the_newer_protocol_comes_back_with_its_answer() {
    let Some(project) = Project::new("confirm") else {
        return;
    };
    let mut assistant = Assistant::new(&project, "modify");
    let ask = |assistant: &mut Assistant, more: Value| {
        assistant.next += 1;
        let mut params = json!({ "name": "erase_chip", "arguments": {}, "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": { "elicitation": { "form": {} } },
        } });
        for (name, value) in more.as_object().unwrap() {
            params[name] = value.clone();
        }
        let id = assistant.next;
        assistant.write(&json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": params }));
        assistant.next_message()["result"].clone()
    };
    let asked = ask(&mut assistant, json!({}));
    assert_eq!(asked["resultType"], "input_required", "{asked}");
    let question = &asked["inputRequests"]["confirm"];
    assert_eq!(question["method"], "elicitation/create");
    let answer = |state: &Value| {
        json!({ "requestState": state, "inputResponses": { "confirm":
            { "action": "accept", "content": { "confirm": true } } } })
    };
    let invented = ask(&mut assistant, answer(&json!("invented")));
    assert_eq!(invented["resultType"], "input_required", "{invented}");
    let done = ask(&mut assistant, answer(&asked["requestState"]));
    assert_eq!(done["resultType"], "complete", "{done}");
    assert_eq!(done["isError"], false, "{done}");
    let again = ask(&mut assistant, answer(&asked["requestState"]));
    assert_eq!(again["resultType"], "input_required", "one yes counts once");
}

#[test]
fn only_the_user_lets_an_assistant_change_option_bytes() {
    let Some(project) = Project::new("options") else {
        return;
    };
    if tools::option_byte_file(0x413).is_none() {
        eprintln!("skipped: STM32CubeProgrammer is missing");
        return;
    }
    let mut assistant = Assistant::older(&project);
    let id = assistant.send_older("program_chip", json!({}));
    assert!(!assistant.receive(id).1);
    let level = || {
        let options: Value = serde_json::from_str(&project.text(&["options", "--json"])).unwrap();
        let groups = options["groups"].as_array().unwrap().iter();
        let mut all = groups.flat_map(|group| group["options"].as_array().unwrap());
        all.find(|one| one["name"] == "BOR_LEV").unwrap()["value"].clone()
    };
    let before = level();
    let changes = json!([{ "name": "BOR_LEV", "value": 0 }]);
    let id = assistant.send_older(
        "change_option_bytes",
        json!({ "changes": changes, "save": false }),
    );
    let (plan, failed) = assistant.receive(id);
    assert!(!failed && plan.contains("BOR_LEV"), "{plan}");
    let wanted = json!({ "changes": changes });
    let id = assistant.send_older("change_option_bytes", wanted.clone());
    let question = assistant.answers("decline", false);
    assert!(
        question.contains("BOR_LEV") && question.contains("To go back"),
        "{question}"
    );
    assert!(assistant.receive(id).1);
    assert_eq!(level(), before);
    let id = assistant.send_older("change_option_bytes", wanted);
    assistant.answers("accept", true);
    let (text, failed) = assistant.receive(id);
    assert!(!failed, "{text}");
    assert_eq!(level(), 0);
}

#[test]
#[cfg(unix)]
fn a_long_build_tells_how_far_it_is() {
    let Some(project) = Project::new("progress") else {
        return;
    };
    let mut config = project::Project::load(&project.0).unwrap();
    config.build.command = "echo '[1/2] Building main.c'; sleep 5; echo done".into();
    config.save(&project.0).unwrap();
    let mut assistant = Assistant::new(&project, "control");
    assistant.write(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "build_project", "arguments": {}, "_meta": { "progressToken": 7 } } }),
    );
    let mut told = Vec::new();
    let last = loop {
        let message = assistant.next_message();
        if message["method"] != "notifications/progress" {
            break message;
        }
        assert_eq!(message["params"]["progressToken"], 7);
        told.push(message["params"].clone());
    };
    assert_eq!(last["id"], 1, "{last}");
    let seconds = told.iter().map(|one| one["progress"].as_f64().unwrap());
    assert!(
        told.len() >= 2 && seconds.is_sorted_by(|a, b| a < b),
        "{told:?}"
    );
    assert!(
        told.iter()
            .any(|one| one["message"] == "[1/2] Building main.c"),
        "{told:?}"
    );
}

#[test]
fn an_assistant_goes_on_in_the_project_that_it_has_created() {
    let Some(project) = Project::new("open") else {
        return;
    };
    let mut assistant = Assistant::new(&project, "modify");
    let created = json!({ "name": "second", "board": "emulator" });
    assistant.call("create_project", created);
    let opened = assistant.call("open_project", json!({ "folder": "second" }));
    assert_eq!(opened["chip"], "STM32F407VG", "{opened}");
    assistant.call(
        "set_up_project",
        json!({ "baud": 9600, "interface": "jtag" }),
    );
    let second = project::Project::load(&project.0.join("second")).unwrap();
    assert_eq!(second.debug.baud, 9600);
    let first = project::Project::load(&project.0).unwrap();
    assert_eq!(first.debug.baud, 115_200, "the other one stays");
    // The next project lies beside, not inside.
    assistant.call(
        "create_project",
        json!({ "name": "third", "board": "emulator" }),
    );
    assert!(project.0.join("third").is_dir());
    let why = assistant.fails("open_project", json!({ "folder": ".." }));
    assert!(why.contains("Only projects inside of"), "{why}");
    let wrong = assistant.fails("set_up_project", json!({ "build": "make" }));
    assert!(wrong.contains("build"), "{wrong}");
    let ports = assistant.call("list_ports", json!({}));
    assert!(ports.is_array(), "{ports}");
    assistant.call("close_serial", json!({}));
    let why = assistant.fails("send_rtt", json!({ "text": "hello\n" }));
    assert!(!why.is_empty());
    assistant.call("open_project", json!({ "folder": "." }));
    let status = assistant.call("status", json!({}));
    assert_eq!(status["state"]["state"], "disconnected", "{status}");
}
