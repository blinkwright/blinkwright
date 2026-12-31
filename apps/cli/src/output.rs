//! Results as text for people.

use std::fmt::Write as _;

use api::{
    Access, AccessLog, Action, Assembly, Breakpoint, BreakpointState, Cell, Comparison, Cores,
    EffectKind, Frame, Heap, Heaps, LaneKind, Location, Memory, Objects, OptionBytes, OptionPlan,
    PeripheralField, PeripheralRegister, ProgramOrigin, Reason, RegisterMeaning, Rule, StackUse,
    State, Status, Stop, ThreadState, Threads, Timeline, Timing, Variable, WatchpointStatus,
};

pub fn config(config: &api::Config) -> String {
    let mut lines = Vec::new();
    let mut menu = &Vec::new();
    for entry in config.entries.iter().chain(&config.unavailable) {
        if entry.menu != *menu {
            menu = &entry.menu;
            lines.push(format!("\n{}", menu.join(" > ")));
        }
        let setting = match (entry.name.as_str(), entry.kind) {
            ("", _) => entry.value.clone(),
            (name, _) => format!("{name}={}", entry.value),
        };
        lines.push(format!("  {setting:<44} {}", entry.prompt));
        if !entry.needs.is_empty() {
            lines.push(format!("    needs {}", entry.needs.join(" and ")));
        }
        for option in entry.options.iter().filter(|o| o.name != entry.value) {
            lines.push(format!("    or {:<39} {}", option.name, option.prompt));
        }
    }
    if lines.is_empty() {
        return "No option found.".into();
    }
    lines.join("\n").trim_start().to_owned()
}

pub fn config_change(config: &api::Config, saved: bool) -> String {
    let mut lines: Vec<_> = config
        .problems
        .iter()
        .map(|why| format!("! {why}"))
        .collect();
    let (new, others): (Vec<_>, Vec<_>) = config.effects.iter().partition(|e| e.is_new);
    if !others.is_empty() {
        lines.push("This also changes:".into());
    }
    for effect in others {
        let (name, from, to) = (&effect.name, &effect.from, &effect.to);
        lines.push(format!("  {name}: {from} -> {to}   {}", effect.prompt));
    }
    if !new.is_empty() {
        lines.push(format!("{} more options are now on by default.", new.len()));
    }
    lines.push(match (saved, config.problems.is_empty()) {
        (true, _) => format!("Saved in {}. Build the project to use it.", config.file),
        (false, true) => format!(
            "Nothing is saved. Without --try it goes into {}.",
            config.file
        ),
        (false, false) => "Nothing is saved.".into(),
    });
    lines.join("\n")
}

/// With `all`, also the settings of each device.
pub fn devices(tree: &api::DeviceTree, all: bool) -> String {
    let mut groups: Vec<&str> = Vec::new();
    for device in &tree.devices {
        if !groups.contains(&device.group.as_str()) {
            groups.push(&device.group);
        }
    }
    let mut lines = vec![tree.board.clone()];
    lines.extend(tree.problems.iter().map(|why| format!("! {why}")));
    if tree.outdated {
        lines.push(
            "The last build does not have all of this yet. Build the project to use it.".to_owned(),
        );
    }
    for group in groups {
        lines.push(format!("\n{group}"));
        for device in tree.devices.iter().filter(|one| one.group == group) {
            lines.extend(device_lines(device, all));
        }
    }
    match tree.devices.is_empty() {
        true => "No device found.".into(),
        false => lines.join("\n").trim_start().to_owned(),
    }
}

fn device_lines(device: &api::Device, all: bool) -> Vec<String> {
    let state = if device.on { "on " } else { "off" };
    let mut lines = vec![format!("  {state} {:<20} {}", device.name, device.title)];
    if !device.uses.is_empty() {
        lines.push(format!("        used as {}", device.uses.join(", ")));
    }
    let pins = device.pins.iter().map(|pin| {
        let shared = match pin.shared.as_slice() {
            [] => String::new(),
            names => format!(" (also {})", names.join(", ")),
        };
        format!("{} {}{shared}", pin.name, pin.role)
            .trim()
            .to_owned()
    });
    let pins: Vec<_> = pins.collect();
    if !pins.is_empty() {
        lines.push(format!("        pins {}", pins.join(", ")));
    }
    if all {
        if let (Some(address), Some(size)) = (device.address, device.size) {
            lines.push(format!("        {address:#010x}, {size:#x} bytes"));
        }
        for property in device.properties.iter().filter(|p| p.is_set) {
            lines.push(format!("        {} = {}", property.name, property.value));
        }
    }
    lines
}

pub fn parts(parts: &[api::Part]) -> String {
    if parts.is_empty() {
        return "No part found. Try one word, such as the name on the chip.".into();
    }
    let lines = parts.iter().map(|part| {
        let mut line = format!("{:<32} {}  {}", part.compatible, part.bus, part.title);
        if !part.needs.is_empty() {
            let names: Vec<_> = part.needs.iter().map(|one| one.name.as_str()).collect();
            line.push_str(&format!("\n    needs {}", names.join(", ")));
        }
        line
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn devices_change(tree: &api::DeviceTree, saved: bool) -> String {
    let all = tree.problems.iter().chain(&tree.warnings);
    let mut lines: Vec<_> = all.map(|why| format!("! {why}")).collect();
    let file = &tree.file;
    lines.push(match (saved, tree.problems.is_empty()) {
        (true, _) => format!("Saved in {file}. Build the project to use it."),
        (false, true) => format!("Nothing is saved. Without --try it goes into {file}."),
        (false, false) => "Nothing is saved.".into(),
    });
    if !tree.options.is_empty() {
        let options: Vec<_> = tree.options.iter().map(|one| format!("{one}=y")).collect();
        lines.push(format!(
            "The driver also needs: blinkwright config set {}",
            options.join(" ")
        ));
    }
    lines.join("\n")
}

/// With `saved`, also what became of the changes.
pub fn profiles(profiles: &[api::BuildProfile]) -> String {
    let line = |p: &api::BuildProfile| {
        if p.configure.is_empty() {
            let mark = if p.is_chosen { "*" } else { " " };
            let is_built = p.suggested_program.is_some();
            let place = p.binary_dir.as_deref().filter(|_| is_built);
            let mut about = vec![p.board.clone()];
            about.push(place.map_or("not built yet".into(), |place| format!("in {place}")));
            about.extend(p.files.iter().map(|file| format!("+ {file}")));
            about.retain(|one| !one.is_empty());
            return format!("{mark} {:<16} {}", p.name, about.join(" · "));
        }
        let program = p.suggested_program.as_ref();
        let program = program.map_or_else(String::new, |path| format!(" · {path}"));
        format!("{} · {}{program}", p.name, p.command)
    };
    profiles.iter().map(line).collect::<Vec<_>>().join("\n")
}

pub fn takes_updates(files: &[String], bluetooth: bool) -> String {
    if files.is_empty() {
        return "The project takes updates already. Build it, and write it once with a probe."
            .into();
    }
    let (send, warning) = match bluetooth {
        true => (
            "blinkwright images send --bluetooth <name>",
            "\nAnybody near the device can now send it a program that is signed with the right \
             key. Make a key of your own with `blinkwright images new-key`.",
        ),
        false => ("blinkwright images send", ""),
    };
    format!(
        "Changed {}. Build the project, and write it once with a probe. From then on, send \
         updates with `{send}`.{warning}",
        files.join(" and ")
    )
}

pub fn keeps_radio(files: &[String], on: bool) -> String {
    match (files.is_empty(), on) {
        (true, true) => "The radio stays alive at a breakpoint already.".into(),
        (true, false) => "The radio stops at a breakpoint already.".into(),
        (false, true) => format!(
            "Changed {}. Build the project, and start debugging again. Do not set breakpoints \
             inside interrupts: they crash the program.",
            files.join(" and ")
        ),
        (false, false) => format!(
            "Changed {}. Build the project, and start debugging again.",
            files.join(" and ")
        ),
    }
}

pub fn nearby(devices: &[api::BluetoothDevice]) -> String {
    if devices.is_empty() {
        return "No device is near that others can connect with. Look whether it has power, and is \
                not connected with a phone."
            .into();
    }
    let line = |device: &api::BluetoothDevice| {
        let name = match device.name.as_str() {
            "" => "without a name",
            name => name,
        };
        let id = device.port.split_once(':').map_or("", |(_, id)| id);
        let strength = device.strength.map(|dbm| format!("{dbm} dBm"));
        let takes = match device.takes_updates {
            true => "  takes updates",
            false => "",
        };
        format!(
            "{name:<28} {:>8}  {id}{takes}",
            strength.unwrap_or_default()
        )
    };
    devices.iter().map(line).collect::<Vec<_>>().join("\n")
}

pub fn device_update(update: &api::DeviceUpdate) -> String {
    let version = &update.version;
    let kept = match update.kept {
        true => String::new(),
        false => "\nIt is on trial: after the next restart the old program is back. Keep it with \
                  `blinkwright images device --keep`."
            .into(),
    };
    match update.was_there {
        true => format!("The device already runs this program, version {version}.{kept}"),
        false => format!(
            "The device runs version {version} now. It took {:.0} s.{kept}",
            update.seconds
        ),
    }
}

pub fn device_images(images: &[api::DeviceImage]) -> String {
    if images.is_empty() {
        return "The device lists no program.".into();
    }
    let lines = images.iter().map(|image| {
        let state = match (image.runs, image.confirmed) {
            (true, true) => "runs",
            (true, false) => "runs on trial, until the next restart",
            _ if image.starts_next => "starts at the next restart",
            _ => "waits",
        };
        format!(
            "Image {}, slot {}  {:<12} {state}",
            image.image, image.slot, image.version
        )
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn images(images: &[api::ProgramImage]) -> String {
    use api::{ImageRole, ImageSignature};
    if images.is_empty() {
        return "Nothing is built yet, or this is no project of Zephyr. Build it first.".into();
    }
    let mut lines = Vec::new();
    for image in images {
        let role = match image.role {
            ImageRole::Program => "the program",
            ImageRole::Bootloader => "the bootloader",
            ImageRole::Other if image.core.is_empty() => "another program",
            ImageRole::Other => "for another core",
        };
        let size = image.size.map(project::linker::arrange::size_text);
        let mut about = vec![role.to_owned(), image.board.clone()];
        about.extend(size);
        about.extend((!image.version.is_empty()).then(|| format!("version {}", image.version)));
        about.retain(|one| !one.is_empty());
        lines.push(format!("{:<16} {}", image.name, about.join(" · ")));
        lines.extend(image.file.iter().map(|file| format!("  {file}")));
        lines.extend(
            image
                .update
                .iter()
                .map(|file| format!("  {file}  for updates")),
        );
        if image.needs_own_port {
            lines.push("  ! Blinkwright builds it, but cannot write it to this core yet.".into());
        }
        match &image.signature {
            Some(ImageSignature::PublicKey(_)) => lines.push(
                "  ! Signed with the public key of MCUboot, so everybody can make an update for \
                 it. Before you give devices away, run `blinkwright images new-key`."
                    .into(),
            ),
            Some(ImageSignature::OwnKey(key)) => lines.push(format!("  Signed with {key}")),
            Some(ImageSignature::Nothing) => {
                lines.push("  ! Not signed. The bootloader takes every program.".into());
            }
            None => {}
        }
    }
    lines.join("\n")
}

pub fn tests(found: &api::ProjectTests) -> String {
    let mut lines: Vec<_> = found
        .tests
        .iter()
        .map(|test| format!("{:<32} {}", test.name, test.folder))
        .collect();
    if lines.is_empty() {
        lines.push("No tests yet. Make a first one with `blinkwright tests new`.".into());
    }
    match &found.board {
        Some(board) if board.note.is_empty() => lines.push(format!("They run on {}.", board.name)),
        Some(board) => lines.push(board.note.clone()),
        None => lines.push(format!("! {}", found.problem)),
    }
    lines.join("\n")
}

pub fn test_report(report: &api::TestReport) -> String {
    use api::TestOutcome;
    let mut lines = Vec::new();
    for suite in &report.suites {
        let word = test_outcome(suite.outcome);
        lines.push(format!("{word:<11} {}  {}", suite.name, suite.reason));
        lines.extend(
            suite
                .place
                .iter()
                .map(|place| format!("  {}", source_line(place))),
        );
        for case in &suite.cases {
            let word = test_outcome(case.outcome);
            lines.push(format!("  {word:<11} {}  {}", case.name, case.reason));
            lines.extend(
                case.place
                    .iter()
                    .map(|place| format!("    {}", source_line(place))),
            );
        }
        let is_bad = matches!(suite.outcome, TestOutcome::Failed | TestOutcome::Error);
        // A place with its reason is enough.
        let is_told = suite.place.is_some() || suite.cases.iter().any(|case| case.place.is_some());
        if is_bad && !is_told {
            lines.extend(suite.log.lines().map(|line| format!("    | {line}")));
        }
    }
    let counts = &report.counts;
    let counted = [
        (counts.passed, "passed"),
        (counts.failed, "failed"),
        (counts.errors, "with errors"),
        (counts.blocked, "blocked"),
        (counts.skipped, "skipped"),
        (counts.only_built, "only built"),
    ];
    let counted = counted.iter().filter(|(count, _)| *count > 0);
    let counted: Vec<_> = counted
        .map(|(count, word)| format!("{count} {word}"))
        .collect();
    if !report.problem.is_empty() {
        lines.push(format!("! {}", report.problem));
    }
    let result = match (report.cancelled, report.success) {
        (true, _) => "Cancelled",
        (_, true) => "Passed",
        (_, false) if counted.is_empty() || !report.problem.is_empty() => "Nothing proven",
        _ => "Failed",
    };
    let counted = match counted.is_empty() {
        true => String::new(),
        false => format!(": {}", counted.join(", ")),
    };
    let (board, seconds) = (&report.board.name, report.seconds);
    lines.push(format!("{result}{counted} on {board} in {seconds:.1} s"));
    let lines: Vec<_> = lines.iter().map(|line| line.trim_end()).collect();
    lines.join("\n")
}

fn test_outcome(outcome: api::TestOutcome) -> &'static str {
    use api::TestOutcome;
    match outcome {
        TestOutcome::Passed => "passed",
        TestOutcome::Failed => "FAILED",
        TestOutcome::Error => "ERROR",
        TestOutcome::Blocked => "blocked",
        TestOutcome::Skipped => "skipped",
        TestOutcome::OnlyBuilt => "only built",
    }
}

fn source_line(place: &api::SourceLine) -> String {
    format!("{}:{}", place.file.display(), place.line)
}

pub fn new_key(key: &str) -> String {
    format!(
        "Made {key}. Build the project: it signs with this key from now on.\n\
         Keep a copy in a safe place. Without it, nobody can update devices with this \
         bootloader. Git ignores it, so it is in no commit.\n\
         Devices that have the old bootloader need the new one once, with a debug probe."
    )
}

pub fn found_targets(all: &[client::FoundTarget]) -> String {
    if all.is_empty() {
        return "No debug probe is connected. Connect the board with its USB cable".into();
    }
    let line = |target: &client::FoundTarget| {
        let name = match target.is_known() {
            true => target.name().to_owned(),
            false if target.problem.is_empty() => format!("{}, unknown chip", target.core),
            false => target.problem.clone(),
        };
        let facts = [&target.chip, &target.core];
        let facts = facts
            .into_iter()
            .filter(|fact| !fact.is_empty() && **fact != name);
        let facts: String = facts.map(|fact| format!(" · {fact}")).collect();
        let facts = if target.is_known() {
            facts
        } else {
            String::new()
        };
        format!("{:<16} {name}{facts}", target.probe_name)
    };
    all.iter().map(line).collect::<Vec<_>>().join("\n")
}

pub fn drivers(all: &client::drivers::Versions) -> String {
    let own = &all.drivers;
    let mut text = format!("{} {} · {}\n", own.name(), own.version, own.device);
    match all.newer() {
        Some(newer) => {
            text += &format!("ST has published {newer}: {}\n", own.notes(newer));
        }
        None if all.problem.is_none() => text += "This is the newest version\n",
        None => {}
    }
    if !own.has_all {
        let (what, help) = client::drivers::ONLY_PINS;
        text += &format!("{what}. {help}\n");
    }
    if let Some(why) = &all.problem {
        text += &format!("Newer versions can be missing. {why}\n");
    }
    text += &format!("\nAll versions: {}\n", all.versions.join(", "));
    text += "Change with `blinkwright drivers --use VERSION`";
    text
}

pub fn changed_drivers(done: &client::drivers::Changed) -> String {
    let mut text = format!("Drivers changed from {} to {}\n", done.from, done.to);
    if let Some(kept) = &done.kept {
        text += &format!(
            "The old ones are in {kept}, because they can have changes of yours. Bring them \
             over, then delete that folder\n"
        );
    }
    if !done.switched_off.is_empty() {
        text += &format!(
            "This version has no {}. Your settings of the HAL no longer switch that on\n",
            done.switched_off.join(", ")
        );
    }
    text += &format!(
        "Build the project now. Go back with `blinkwright drivers --use {}`",
        done.from
    );
    text
}

pub fn partitions(all: &api::Partitions, saved: Option<bool>) -> String {
    use project::linker::arrange::size_text;
    let mut lines = Vec::new();
    for memory in &all.memories {
        lines.push(format!("{}  {}", memory.name, size_text(memory.size)));
        let mut next = 0;
        let free = |from: u64, to: u64| {
            let size = size_text(to - from);
            format!("  {from:#010x}  {size:>10}  free")
        };
        for one in &memory.partitions {
            if one.offset > next {
                lines.push(free(next, one.offset));
            }
            let mut notes = Vec::new();
            notes.extend((!one.title.is_empty()).then_some(one.title.as_str()));
            notes.extend(one.holds_program.then_some("the program"));
            notes.extend(one.own.then_some("changed by the project"));
            let (size, notes) = (size_text(one.size), notes.join(", "));
            let line = format!(
                "  {:#010x}  {size:>10}  {:<20} {notes}",
                one.offset, one.name
            );
            lines.push(line.trim_end().into());
            next = next.max(one.offset + one.size);
        }
        if next < memory.size {
            lines.push(free(next, memory.size));
        }
    }
    if lines.is_empty() {
        return "This board has no flash that can be divided.".into();
    }
    lines.push(String::new());
    let has_program = |memory: &api::PartitionMemory| {
        let mut all = memory.partitions.iter();
        all.any(|one| one.holds_program && one.offset > 0)
    };
    if !all.uses_partition && all.memories.iter().any(has_program) {
        lines.push(
            "The last build has no bootloader, so its program begins at the start of the flash \
             and ignores its partition."
                .into(),
        );
    }
    let notes = all.problems.iter().chain(&all.warnings);
    lines.extend(notes.map(|why| format!("! {why}")));
    let files = [&all.file, &all.bootloader_file].map(String::as_str);
    let files: Vec<_> = files.into_iter().filter(|name| !name.is_empty()).collect();
    let files = files.join(" and ");
    lines.extend(match saved {
        Some(true) => Some(format!("Saved in {files}. Build the project to use it.")),
        Some(false) if all.problems.is_empty() => Some(format!(
            "Nothing is saved. Without --try it goes into {files}."
        )),
        Some(false) => Some("Nothing is saved.".into()),
        None => None,
    });
    lines.join("\n").trim_end().to_owned()
}

pub fn loaders(loaders: &[api::LoaderEntry]) -> String {
    if loaders.is_empty() {
        return "ST has no loader for this family. Install STM32CubeProgrammer, or name your own \
                .stldr file as flash_loader in blinkwright.toml"
            .into();
    }
    let line = |loader: &api::LoaderEntry| {
        let mark = if loader.for_chip { "*" } else { " " };
        format!("{mark} {:<44} {}", loader.name, loader.place())
    };
    let mut lines: Vec<_> = loaders.iter().map(line).collect();
    if loaders.iter().any(|loader| loader.for_chip) {
        lines.push("* made for a board with this chip".into());
    }
    lines.join("\n")
}

pub fn place(location: &Location) -> String {
    format!("{}:{}", location.file.display(), location.line)
}

/// How other clients call this one.
pub const OWN_NAME: &str = "the command line";

pub fn actions(actions: &[Action]) -> String {
    if actions.is_empty() {
        return "Nobody has done anything to the chip yet".into();
    }
    let now = versions::now();
    let line = |action: &Action| {
        let time = versions::ago(action.time, now);
        format!("{time:<16} {} {}", action.by.name, action.what)
    };
    actions.iter().map(line).collect::<Vec<_>>().join("\n")
}

pub fn state(state: &State) -> String {
    match state {
        State::Disconnected => "Not connected".into(),
        State::Busy { action, .. } => action.clone(),
        State::Running => "Running".into(),
        State::Halted(stop) => stopped(stop),
    }
}

fn stopped(stop: &Stop) -> String {
    let reason = match stop.reason {
        Reason::Request | Reason::Step => "Halted",
        Reason::Breakpoint => "Stopped at a breakpoint",
        Reason::Watchpoint => "Stopped at a data access",
        Reason::Fault => "Crashed",
        Reason::Start => "Ready to run",
    };
    let other = stop.by.as_ref().filter(|by| by.name != OWN_NAME);
    let by = other.map_or_else(String::new, |by| format!(" by {}", by.name));
    let by = match stop.reason {
        Reason::Start => String::new(),
        _ => by,
    };
    let core = stop
        .core
        .map_or_else(String::new, |core| format!(" on core {core}"));
    let mut text = match &stop.function {
        Some(function) => format!("{reason}{by}{core} in {function}"),
        None => format!("{reason}{by}{core} at {:#010x}", stop.address),
    };
    if let Some(location) = &stop.location {
        write!(text, ", {}", place(location)).ok();
    }
    for line in &stop.explanation {
        write!(text, "\n  {line}").ok();
    }
    if stop.inexact {
        text.push_str(
            "\n  The write that failed is before this line. `blinkwright reset --exact` starts the \
             program again, and its next crash names the exact line",
        );
    }
    text
}

pub fn status(status: &Status) -> String {
    let mut lines = vec![format!("Project  {}", status.project)];
    if !status.chip.is_empty() {
        lines.push(format!("Chip     {}", status.chip));
    }
    if let Some(program) = &status.program {
        lines.push(format!("Program  {}", program.display()));
    }
    if let Some(connection) = &status.connection {
        lines.push(format!("Probe    {}", connection.description));
        let device = connection.device.iter().map(|name| format!(", {name}"));
        let device: String = device.collect();
        lines.push(format!("Core     {}{device}", connection.core));
        if let Some(mv) = connection.voltage_mv {
            lines.push(format!("Voltage  {:.2} V", f64::from(mv) / 1000.0));
        }
    }
    lines.push(format!("State    {}", state(&status.state)));
    lines.join("\n")
}

pub fn variable(name: &str, value: &Variable) -> String {
    format!("{name} = {}", value.text)
}

pub fn breakpoint(breakpoint: &Breakpoint) -> String {
    let state = match &breakpoint.state {
        BreakpointState::Ready { line } if *line != breakpoint.line => {
            format!("stops at line {line}")
        }
        other => point_state(other),
    };
    let place = place(&breakpoint.location());
    format!(
        "{place}  {state}{}",
        rule(&breakpoint.rule, breakpoint.hits)
    )
}

pub fn slots(slots: api::Slots) -> String {
    format!(
        "{} of {} places for lines and {} of {} for variables are taken",
        slots.lines_used, slots.lines, slots.variables_used, slots.variables
    )
}

pub fn watchpoint(status: &WatchpointStatus) -> String {
    let watchpoint = &status.watchpoint;
    let access = match watchpoint.access {
        Access::Change => "changes",
        Access::Write => "is written",
        Access::Read => "is read",
        Access::Any => "is used",
    };
    let state = point_state(&status.state);
    let rule = rule(&watchpoint.rule, status.hits);
    format!("{} {access}  {state}{rule}", watchpoint.expression)
}

fn point_state(state: &BreakpointState) -> String {
    match state {
        BreakpointState::Waiting => "waits for the first build".into(),
        BreakpointState::Ready { .. } => "ready".into(),
        BreakpointState::NoCode => "no code here".into(),
        BreakpointState::NoSlot { limit } => format!("the chip allows only {limit} at once"),
        BreakpointState::Wrong { why } => why.clone(),
    }
}

fn rule(rule: &Rule, hits: u32) -> String {
    let mut text = String::new();
    if !rule.condition.is_empty() {
        write!(text, ", if {}", rule.condition).ok();
    }
    if rule.skip > 0 {
        write!(text, ", passes {} times", rule.skip).ok();
    }
    if !rule.message.is_empty() {
        write!(text, ", prints \"{}\"", rule.message).ok();
    }
    if hits > 0 {
        write!(text, ", {hits} hits").ok();
    }
    text
}

pub fn stack(frames: &[Frame]) -> String {
    let line = |(index, frame): (usize, &Frame)| {
        let place = match &frame.location {
            Some(location) => place(location),
            None => format!("{:#010x}", frame.address),
        };
        format!("{index:>2}  {}  {place}", frame.function)
    };
    let lines: Vec<_> = frames.iter().enumerate().map(line).collect();
    lines.join("\n")
}

pub fn timing(timing: &Timing) -> String {
    if timing.samples == 0 && timing.interrupts.is_empty() {
        return "nothing was received. Is the SWO pin of the chip connected to the probe, and not \
                used by the program for something else? If it worked before, pull the cable of the \
                probe and connect it again."
            .into();
    }
    let percent = |share: f32| format!("{:>5.1} %", share * 100.0);
    let mut lines = vec![format!(
        "{:.2} s at {} MHz, {} samples{}",
        timing.seconds,
        f64::from(timing.core_clock_hz) / 1e6,
        timing.samples,
        match timing.lost {
            0 => String::new(),
            lost => format!(", {lost} gaps, so some interrupts are missing"),
        }
    )];
    lines.push(format!("{}  asleep", percent(timing.sleep)));
    lines.extend(timing.functions.iter().map(|function| {
        let place = function.location.as_ref().map(place).unwrap_or_default();
        let line = format!("{}  {}  {place}", percent(function.share), function.name);
        line.trim_end().to_owned()
    }));
    if !timing.interrupts.is_empty() {
        lines.push(format!(
            "\n{:<28} {:>9} {:>10} {:>11} {:>11} {:>11}",
            "interrupt", "share", "per second", "shortest us", "average us", "longest us"
        ));
    }
    lines.extend(timing.interrupts.iter().map(|interrupt| {
        format!(
            "{:<28} {:>9} {:>10.1} {:>11.2} {:>11.2} {:>11.2}",
            interrupt.name,
            percent(interrupt.share),
            interrupt.per_second,
            interrupt.shortest_us,
            interrupt.average_us,
            interrupt.longest_us
        )
    }));
    lines.join("\n")
}

pub fn accesses(log: &AccessLog) -> String {
    let entries = log.entries.iter().map(|entry| {
        let kind = if entry.written { "write" } else { "read" };
        let place = entry.location.as_ref().map(place).unwrap_or_default();
        let line = format!(
            "{:>12.3} ms  {:<20} {kind:<5} {:>12}  {}  {place}",
            entry.seconds * 1000.0,
            entry.variable,
            entry.value,
            entry.function.as_deref().unwrap_or_default(),
        );
        line.trim_end().to_owned()
    });
    let mut lines: Vec<_> = entries.collect();
    lines.extend(log.variables.iter().map(|one| {
        let (reads, writes) = (one.reads, one.writes);
        format!("{}: {reads} reads, {writes} writes", one.expression)
    }));
    lines.push(format!("{:.2} s", log.seconds));
    if log.lost > 0 {
        lines.push(format!(
            "{} gaps: more came at once than the chip can send, so some accesses are missing",
            log.lost
        ));
    }
    lines.join("\n")
}

pub fn timeline(timeline: &Timeline, most: usize) -> String {
    let mut events: Vec<(f64, String)> = Vec::new();
    for lane in &timeline.lanes {
        events.extend(lane.spans.iter().map(|span| {
            let length = (span.end - span.start) * 1e6;
            let length = match length {
                0.0 => format!("less than {:.2} us", timeline.step * 1e6),
                ..1.0 => format!("{length:.2} us"),
                _ => format!("{length:.1} us"),
            };
            (span.start, format!("{:<24} {length}", lane.name))
        }));
        events.extend(lane.points.iter().map(|point| {
            let equals = if lane.kind == LaneKind::Variable {
                "= "
            } else {
                ""
            };
            (
                point.at,
                format!("{:<24} {equals}{}", lane.name, point.text),
            )
        }));
    }
    if events.is_empty() {
        return "nothing was received. Does the program run, and is the SWO pin of the chip \
                connected to the probe?"
            .into();
    }
    events.extend(timeline.gaps.iter().map(|at| (*at, "- gap -".into())));
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let shown = events.iter().skip(events.len().saturating_sub(most));
    let mut lines: Vec<_> = shown
        .map(|(at, text)| format!("{:>12.3} ms  {text}", at * 1000.0))
        .collect();
    let length = (timeline.end - timeline.start).max(f64::EPSILON);
    lines.push(String::new());
    lines.extend(timeline.lanes.iter().map(|lane| match lane.kind {
        LaneKind::Interrupt | LaneKind::Task => format!(
            "{:<24} {:>7} times {:>6.1} %",
            lane.name,
            lane.count,
            lane.busy / length * 100.0
        ),
        _ => format!("{:<24} {:>7} times", lane.name, lane.count),
    }));
    lines.push(format!("{length:.2} s"));
    if timeline.lost > 0 {
        lines.push(format!(
            "{} gaps: more came at once than the chip can send, so some events are missing",
            timeline.lost
        ));
    }
    lines.join("\n")
}

pub fn cores(list: &Cores) -> String {
    let lines = list.cores.iter().map(|core| {
        let mark = if core.index == list.selected {
            "*"
        } else {
            " "
        };
        let place = match (&core.function, &core.location) {
            _ if !core.is_used => "waits until the program starts it".into(),
            (Some(function), Some(location)) => format!("{function}, {}", place(location)),
            (Some(function), None) => function.clone(),
            (None, _) => format!("{:#010x}", core.address),
        };
        format!("{mark} core {}  {place}", core.index)
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub fn threads(list: &Threads) -> String {
    let mut lines = vec![format!(
        "{:<20} {:<10} {:>4}  {:<22} {:<10} {}",
        "thread", "state", "prio", "stack used, highest", "can need", "in"
    )];
    for thread in &list.threads {
        let mark = if list.selected == Some(thread.id) {
            "*"
        } else {
            ""
        };
        let state = match thread.core {
            Some(core) => format!("{} {core}", thread_state(thread.state)),
            None => thread_state(thread.state).to_owned(),
        };
        let stack = thread.stack.map_or_else(String::new, |stack| {
            let bytes = |value: Option<u32>| value.map_or("?".into(), |value| value.to_string());
            let (used, highest) = (bytes(stack.used), bytes(stack.highest));
            format!("{used}, {highest} of {}", stack.size)
        });
        let needed = thread.stack.and_then(|stack| {
            let more = if stack.needs_more { " +" } else { "" };
            let mark = if stack.is_too_small() { "!" } else { "" };
            Some(format!("{}{more}{mark}", stack.needed?))
        });
        let location = thread.location.as_ref().map(place).unwrap_or_default();
        let line = format!(
            "{:<20} {state:<10} {:>4}  {stack:<22} {:<10} {}  {location}",
            format!("{mark}{}", thread.name),
            thread.priority,
            needed.unwrap_or_default(),
            thread.function.as_deref().unwrap_or(""),
        );
        lines.push(line.trim_end().to_owned());
    }
    let stacks = || list.threads.iter().filter_map(|thread| thread.stack);
    if stacks().any(|stack| stack.needs_more) {
        lines.push("+  at least: not all calls can be followed".into());
    }
    if stacks().any(|stack| stack.is_too_small()) {
        lines.push("!  the stack is smaller than what the code can need".into());
    }
    lines.join("\n")
}

pub fn objects(list: &Objects) -> String {
    if list.objects.is_empty() {
        return format!("{} has no queues, semaphores or timers yet", list.system);
    }
    let mut lines = vec![format!(
        "{:<10} {:<28} {:<34} {}",
        "kind", "name", "state", "waiting"
    )];
    for object in &list.objects {
        let name = object.name.clone();
        let waiting = object.waiting.iter().map(|one| match one.sends {
            true => format!("{} to send", one.name),
            false => one.name.clone(),
        });
        let line = format!(
            "{:<10} {:<28} {:<34} {}",
            object.kind.text(),
            name.unwrap_or_else(|| format!("{:#010x}", object.id)),
            object.state(list.ticks_per_second),
            waiting.collect::<Vec<_>>().join(", ")
        );
        lines.push(line.trim_end().to_owned());
    }
    lines.join("\n")
}

pub fn heaps(all: &Heaps) -> String {
    let one = |heap: &Heap| {
        let grows = if heap.grows { ", and it can grow" } else { "" };
        let mut lines = vec![format!(
            "{}: {} of {} bytes used{grows}",
            heap.name, heap.used, heap.size
        )];
        lines.push(format!(
            "{} bytes free, the largest piece has {}",
            heap.free, heap.largest_free
        ));
        if let Some(lowest) = heap.lowest_free {
            lines.push(format!("{lowest} bytes were free at the worst time"));
        }
        if let (Some(taken), Some(back)) = (heap.taken, heap.given_back) {
            lines.push(format!("taken {taken} times, given back {back} times"));
        }
        if let Some(problem) = &heap.problem {
            lines.push(format!("!  {}", problem.text()));
        }
        if !heap.blocks.is_empty() {
            lines.push(format!(
                "{:<12} {:>8}  {:<5} owner",
                "address", "size", "state"
            ));
        }
        for block in &heap.blocks {
            let state = if block.used { "used" } else { "free" };
            let owner = block.owner.as_deref().unwrap_or_default();
            let line = format!(
                "{:#010x}   {:>8}  {state:<5} {owner}",
                block.address, block.size
            );
            lines.push(line.trim_end().to_owned());
        }
        if heap.more_blocks > 0 {
            lines.push(format!("and {} more blocks", heap.more_blocks));
        }
        lines.join("\n")
    };
    all.heaps.iter().map(one).collect::<Vec<_>>().join("\n\n")
}

pub fn erase_plan(chip: &str) -> String {
    let rest = if project::erases_settings(chip) {
        "Its settings are lost too, such as the pin for the reset. A locked chip is open afterwards."
    } else if project::is_esp32(chip) {
        "The bootloader, the partitions and stored settings are lost too, such as the Wi-Fi password. The eFuses stay."
    } else {
        "A locked chip is open afterwards, and a J-Link can take write protection away. The other option bytes and memory beside the chip stay."
    };
    format!(
        "This erases the whole flash of the {chip}: the program, and data that it keeps there.\n\
         {rest} `blinkwright flash` writes your \
         program again.\n\n\
         Nothing was changed. To do it, add: --confirm {chip}"
    )
}

pub fn option_plan(plan: &OptionPlan) -> String {
    let mut lines = vec!["This would change:".to_owned()];
    lines.extend(plan.steps.iter().map(|step| format!("  {}", step.text())));
    lines.push(String::new());
    let effects = plan.effects.iter();
    lines.extend(effects.map(|one| match one.kind {
        EffectKind::Note => format!("{}. {}", one.headline, one.detail),
        _ => format!("! {}. {}", one.headline, one.detail),
    }));
    let back = plan.back.iter();
    let back = back.map(|one| format!("{}=0x{:X}", one.name, one.value));
    let back: Vec<_> = back.collect();
    let erases = if plan.back_erases {
        ", which erases the whole flash"
    } else {
        ""
    };
    lines.push(format!(
        "\nTo go back: options set {}{erases}",
        back.join(" ")
    ));
    let erase = if plan.erases { " --erase" } else { "" };
    lines.push(format!(
        "Nothing was changed. To do it, add: --confirm {}{erase}",
        plan.confirm
    ));
    lines.join("\n")
}

pub fn option_bytes(bytes: &OptionBytes) -> String {
    let mut lines = vec![bytes.chip.clone()];
    for group in &bytes.groups {
        lines.push(format!("\n{}", group.name));
        for option in &group.options {
            let line = format!(
                "  {:<14} {:<10} {}",
                option.name,
                option.hex(),
                option.explained()
            );
            lines.push(line.trim_end().to_owned());
        }
    }
    if bytes.incomplete {
        lines.push(format!("\n{}", OptionBytes::INCOMPLETE));
    }
    lines.join("\n")
}

fn thread_state(state: ThreadState) -> &'static str {
    match state {
        ThreadState::Running => "running",
        ThreadState::Ready => "ready",
        ThreadState::Waiting => "waiting",
        ThreadState::Sleeping => "sleeping",
        ThreadState::Suspended => "suspended",
        ThreadState::Ended => "ended",
    }
}

pub fn assembly(assembly: &Assembly) -> String {
    let mut lines = Vec::new();
    if let Some(function) = &assembly.function {
        lines.push(format!("{function}:"));
    }
    for instruction in &assembly.instructions {
        if let (Some(source), Some(location)) = (&instruction.source, &instruction.location) {
            lines.push(format!("{:>5}  {source}", location.line));
        }
        let line = format!(
            "    {:08x}  {:<10} {:<8} {}",
            instruction.address, instruction.code, instruction.name, instruction.arguments
        );
        lines.push(line.trim_end().to_owned());
    }
    lines.join("\n")
}

pub fn stack_use(stack: &StackUse) -> String {
    let size = stack.top - stack.limit;
    let thread = stack.thread.iter().map(|name| format!("thread   {name}"));
    let mut lines: Vec<_> = thread.collect();
    lines.push(format!(
        "size     {size} bytes, {:#010x} down to {:#010x} ({})",
        stack.top, stack.limit, stack.below
    ));
    match stack.used {
        Some(used) => lines.push(format!("used     {used} bytes now")),
        None => lines.push("used     known when the program is halted".into()),
    }
    match stack.highest {
        Some(highest) if stack.thread.is_some() => {
            lines.push(format!("highest  {highest} bytes since the thread started"));
        }
        Some(highest) => lines.push(format!(
            "highest  {highest} bytes since the measurement began"
        )),
        None if stack.thread.is_some() => lines.push("highest  not known".into()),
        None => lines.push("highest  not measured, see `stack --measure`".into()),
    }
    if stack.overflow {
        lines.push("the stack is too small and overwrites other memory".into());
    }
    lines.join("\n")
}

pub fn origin(origin: &ProgramOrigin) -> String {
    let mut lines = vec![versions::describe_chip(origin)];
    lines.extend(origin.changed.iter().map(|name| format!("  {name}")));
    if origin.number_changed > origin.changed.len() {
        lines.push("  …".into());
    }
    if let Some(time) = origin.built {
        let time = versions::ago(time, versions::now()).to_lowercase();
        lines.push(format!("Compiled {time}"));
    }
    lines.join("\n")
}

pub fn comparison(result: &Comparison) -> String {
    if result.differences.is_empty() {
        return format!("{} bytes are equal", result.compared);
    }
    let digits = |bytes: &[u8]| -> String {
        let shown = bytes.iter().take(16).map(|byte| format!("{byte:02x}"));
        shown.collect::<Vec<_>>().join(" ")
    };
    let mut lines = vec![format!(
        "{:<10}{:<8}{:<49}on the chip",
        "address", "bytes", "expected"
    )];
    lines.extend(result.differences.iter().map(|difference| {
        format!(
            "{:08x}  {:<8}{:<49}{}",
            difference.address,
            difference.length,
            digits(&difference.wanted),
            digits(&difference.found)
        )
    }));
    lines.join("\n")
}

pub fn register(register: &PeripheralRegister, value: Option<u32>) -> String {
    let digits = register.size.div_ceil(4) as usize;
    let value = match value {
        Some(value) => format!("0x{value:0digits$x}"),
        None if !register.readable => "write only".into(),
        None if register.changes_when_read => "changes when read".into(),
        None => "not available".into(),
    };
    let name = &register.name;
    format!("{name:<12} {value:<18} {}", register.description)
}

/// What a project of another tool has, and what an import writes.
pub fn import(
    one: &project::import::Candidate,
    names: &[String],
    plan: &Result<project::import::Plan, String>,
    written: bool,
) -> String {
    let mut lines = vec![
        format!("{} · {} · {}", one.tool.name(), one.file, one.configuration),
        format!("Device         {}", one.device),
        format!(
            "Contents       source files: {}, include folders: {}, definitions: {}",
            one.sources.len(),
            one.includes.len(),
            one.defines.len()
        ),
    ];
    if names.len() > 1 {
        lines.push(format!("Configurations {}", names.join(", ")));
    }
    let notes = match plan {
        Err(problem) => {
            lines.push(format!("\nCannot be imported yet: {problem}"));
            &one.notes
        }
        Ok(plan) => {
            let title = if written {
                "Written"
            } else {
                "An import writes"
            };
            lines.push(format!("\n{title}:"));
            lines.extend(plan.files.iter().map(|(name, _)| format!("  {name}")));
            let settings = plan.settings.iter();
            lines.extend(settings.map(|text| format!("  {}: {text}", project::FILE_NAME)));
            &plan.notes
        }
    };
    if !notes.is_empty() {
        lines.push("\nPlease check:".into());
        lines.extend(notes.iter().map(|note| format!("  {note}")));
    }
    if plan.is_ok() && !written {
        lines.push("\nTo import, run it again with --write".into());
    }
    lines.join("\n")
}

/// What a register or field is for, without a value.
pub fn meaning(meaning: &RegisterMeaning) -> String {
    let register = &meaning.register;
    let others = if meaning.exact { "" } else { " and others" };
    let mut lines = vec![format!(
        "{}.{}{others}  {:#010x}  {}",
        meaning.peripheral, register.name, register.address, register.description
    )];
    let line = |field: &PeripheralField| {
        let (bits, name) = (bits(field), &field.name);
        format!("  {bits:>5}  {name:<12} {}", field.description)
    };
    match &meaning.field {
        Some(field) => {
            lines.push(line(field));
            lines.extend(field.choices.iter().map(|choice| {
                let (value, name) = (choice.value, &choice.name);
                format!("         {value:#x} {name}  {}", choice.description)
            }));
        }
        None => lines.extend(register.fields.iter().map(line)),
    }
    lines.join("\n")
}

fn bits(field: &PeripheralField) -> String {
    match field.width {
        1 => field.offset.to_string(),
        width => format!("{}:{}", field.offset + width - 1, field.offset),
    }
}

pub fn field(field: &PeripheralField, value: u32) -> String {
    let bits = bits(field);
    let choice = field
        .choice(value)
        .map(|choice| format!(" {}", choice.name));
    let value = format!("{value:#x}{}", choice.unwrap_or_default());
    let name = &field.name;
    format!("  {bits:>5}  {name:<12} {value:<12} {}", field.description)
}

pub fn memory(memory: &Memory) -> String {
    let rows = memory.data.chunks(16).enumerate().map(|(row, bytes)| {
        let address = memory.address.wrapping_add(row as u32 * 16);
        let digits: Vec<_> = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let text = bytes.iter().map(|&byte| match byte {
            b' '..=b'~' => byte as char,
            _ => '.',
        });
        let text: String = text.collect();
        format!("{address:08x}  {:<47}  {text}", digits.join(" "))
    });
    rows.collect::<Vec<_>>().join("\n")
}

/// Memory as variables. A dot stands where no variable is.
pub fn cells(cells: &[Cell]) -> String {
    let width = |text: fn(&Cell) -> &str| {
        let widths = cells.iter().map(|cell| text(cell).chars().count());
        widths.max().unwrap_or(0).min(40)
    };
    let (names, texts) = (width(|cell| &cell.name), width(|cell| &cell.text));
    let rows = cells.iter().map(|cell| {
        let name = if cell.name.is_empty() {
            "."
        } else {
            &cell.name
        };
        let row = format!(
            "{:08x}  {name:<names$}  {:<texts$}  {}",
            cell.address, cell.text, cell.type_name
        );
        row.trim_end().to_owned()
    });
    rows.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use api::{Cell, Memory};

    #[test]
    fn variables_in_memory_stand_in_columns() {
        let cell = |name: &str, type_name: &str, address, text: &str| Cell {
            name: name.into(),
            type_name: type_name.into(),
            address,
            size: 2,
            text: text.into(),
        };
        let cells = [
            cell("motor.speed", "int16_t", 0x2000_0000, "-3"),
            cell("", "", 0x2000_0002, "00 00"),
        ];
        assert_eq!(
            super::cells(&cells),
            "20000000  motor.speed  -3     int16_t\n20000002  .            00 00"
        );
    }

    #[test]
    fn memory_looks_like_a_table() {
        let memory = Memory {
            address: 0x2000_0000,
            data: b"RTT\0\x01abcdefghijkl".into(),
        };
        assert_eq!(
            super::memory(&memory),
            "20000000  52 54 54 00 01 61 62 63 64 65 66 67 68 69 6a 6b  RTT..abcdefghijk\n\
             20000010  6c                                               l"
        );
    }
}
