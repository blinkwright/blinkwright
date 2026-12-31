//! Blinkwright for the command line. It talks to the same engine as the
//! window, so both can work on one session at the same time.

mod arguments;
mod assistants;
mod board_test;
mod output;

use std::{
    collections::BTreeMap,
    env,
    io::{IsTerminal as _, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

use api::*;
use arguments::{
    Arguments, Break, Command, ConfigCommand, DevicesCommand, ImagesCommand, MemoryCommand,
    OptionsCommand, PackagesCommand, PeripheralCommand, ProfileKind, ProfilesAction, SdkCommand,
    SkillCommand, StateAction, TestsCommand,
};
use clap::Parser as _;
use client::Client;
use project::{Choices, Project};
use serde::Serialize;
use settings::Settings;
use tools::Tool;

type Result<T, E = String> = std::result::Result<T, E>;

/// How long a step may take before the command gives up.
const STEP_TIME: Duration = Duration::from_secs(10);
const ENDED: &str = "the connection to the chip has ended";
const MOST_CHIPS: usize = 50;

/// Tells what one of ST's programs does, because that can take a minute.
struct StepsOfCube {
    program: &'static str,
    is_quiet: bool,
}

impl client::Follower for StepsOfCube {
    fn is_cancelled(&self) -> bool {
        false
    }

    fn begins(&self, part: client::Part) {
        let what = match part {
            client::Part::Chip => "starts and reads the chip",
            client::Part::Code => "generates the code",
            client::Part::Prepare => return,
        };
        if !self.is_quiet {
            eprintln!("{} {what}…", self.program);
        }
    }
}

fn main() -> ExitCode {
    // The same program is also the engine, in a process of its own.
    if let Some(result) = client::run_engine() {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    let arguments = Arguments::parse();
    let json = arguments.json;
    match run(arguments) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            if json {
                print_json(&serde_json::json!({ "error": error }));
            } else {
                eprintln!("error: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn print_json(value: &impl Serialize) {
    let text = serde_json::to_string_pretty(value).expect("results are valid JSON");
    print_line(&text);
}

/// Ends quietly when the reader, for example `head`, has enough.
fn print_line(text: &str) {
    if writeln!(std::io::stdout(), "{text}").is_err() {
        std::process::exit(0);
    }
}

/// Whether nothing can be replaced here. The engine could not write there
/// either: its `/dev/stdout` is another one.
fn takes_a_stream(file: &Path) -> bool {
    const OWN: [&str; 4] = ["/dev/stdout", "/dev/stderr", "/dev/fd", "/proc/self"];
    // Windows makes `\\.\NUL` of `NUL`, and tells nothing about it.
    let is_device = cfg!(windows) && file.to_string_lossy().starts_with(r"\\.\");
    let is_own = cfg!(unix) && OWN.iter().any(|own| file.starts_with(own));
    let is_other = |meta: std::fs::Metadata| !meta.is_file() && !meta.is_dir();
    is_device || is_own || std::fs::metadata(file).is_ok_and(is_other)
}

fn serial_input(
    mut input: impl std::io::BufRead,
    sender: std::sync::mpsc::SyncSender<Result<String>>,
) {
    use std::io::{BufRead as _, Read as _};
    const LIMIT: usize = 64 * 1024;
    loop {
        let mut line = String::new();
        match input.by_ref().take(LIMIT as u64 + 1).read_line(&mut line) {
            Ok(0) => break,
            Ok(n) if n > LIMIT => {
                sender
                    .send(Err(
                        "Serial input line exceeds 64 KiB. Send shorter lines.".into()
                    ))
                    .ok();
                break;
            }
            Ok(_) => {}
            Err(error) => {
                sender
                    .send(Err(format!("Cannot read serial input: {error}")))
                    .ok();
                break;
            }
        }
        if line.ends_with("\r\n") {
            line.truncate(line.len() - 2);
        }
        if !line.ends_with('\n') {
            line.push('\n');
        }
        if sender.send(Ok(line)).is_err() {
            break;
        }
    }
}

struct Session {
    folder: PathBuf,
    json: bool,
    client: Client,
    events: Receiver<client::events::Pending>,
}

/// Tells about a newer version, and installs it if the user wants it.
fn update(install: bool, json: bool) -> Result<()> {
    let report = updates::report()?;
    let Some(newest) = &report.newest else {
        if json {
            print_json(&report);
        } else {
            print_line(&format!("Version {} is the newest version", report.version));
        }
        return Ok(());
    };
    if !install {
        if json {
            print_json(&report);
            return Ok(());
        }
        print_line(&format!(
            "Version {newest} is available. This is {}.",
            report.version
        ));
        print_line(&format!(
            "What is new: {}",
            report.notes.as_deref().unwrap_or(updates::PAGE)
        ));
        if let Some(advice) = report.advice {
            print_line(advice);
        }
        return Ok(());
    }
    updates::place().map_err(|why| format!("{} {}", why.advice(), updates::PAGE))?;
    let release = updates::found().ok_or("The new version is gone. Try again.")?;
    if !json {
        eprintln!("Downloading version {newest}");
    }
    updates::prepare(&release, |_| true)?;
    let version = updates::install_here().map_err(|why| match updates::ready() {
        Some(ready) => {
            format!(
                "{why}. Version {ready} is ready, and is installed when the window starts next."
            )
        }
        None => why,
    })?;
    if json {
        print_json(&serde_json::json!({ "installed": version }));
    } else {
        print_line(&format!("Version {version} is installed"));
    }
    Ok(())
}

fn print_exports(
    image: &project::export::Image,
    written: &[project::export::Written],
    start: &Path,
) {
    use project::size::bytes;
    let short = |path: &Path| {
        path.strip_prefix(start)
            .unwrap_or(path)
            .display()
            .to_string()
    };
    for source in &image.sources {
        print_line(&format!("From {}", short(source)));
    }
    for file in written {
        print_line(&format!(
            "{}   {}, starts at {:#010X}",
            short(&file.file),
            bytes(file.size),
            file.address
        ));
    }
}

fn print_misra_rules(wanted: &project::Analysis, rules: &[client::analysis::MisraRule]) {
    if !wanted.wants_misra() {
        return print_line(
            "MISRA C is off in this project. Switch it on with `blinkwright misra --check on`.",
        );
    }
    let edition = &wanted.misra;
    for rule in rules {
        let state = if rule.on { "on " } else { "off" };
        print_line(&format!("{state} {:<6} {}", rule.number, rule.about));
    }
    let on = rules.iter().filter(|rule| rule.on).count();
    let all = rules.len();
    print_line(&format!("MISRA C:{edition}: {on} of {all} rules are on"));
}

fn print_analysis(report: &client::analysis::Report) {
    for finding in &report.findings {
        print_line(&format!(
            "{}:{}:{}: {}: {} [{}]",
            finding.file,
            finding.line,
            finding.column,
            if finding.error { "error" } else { "warning" },
            finding.message,
            finding.rules.join(",")
        ));
    }
    for unread in &report.unread {
        print_line(&format!("Not checked: {}. {}", unread.file, unread.why));
    }
    for note in &report.notes {
        print_line(note);
    }
    print_line(&format!("{} · {}", report.summary(), report.tool));
    if report.skipped > 0 {
        print_line(&format!(
            "{} files in folders of vendors were left out. Name a file to check it.",
            report.skipped
        ));
    }
}

fn print_plan(plan: &client::build_plan::Plan, calls: bool) {
    for step in &plan.steps {
        print_line(&format!(
            "{} in {}",
            step.kind.label(),
            step.folder.display()
        ));
        print_line(&format!("  {}", step.command));
        if let Some(seconds) = step.timeout_seconds {
            let after = if step.may_fail {
                "the next one runs even if it fails"
            } else {
                "the build stops if it fails"
            };
            print_line(&format!("  At most {seconds} s, {after}"));
        }
    }
    for folder in &plan.folders {
        print_line(&format!("First in PATH: {}", folder.display()));
    }
    for (name, value) in &plan.variables {
        print_line(&format!("{name}={value}"));
    }
    if !plan.sources.is_empty() {
        print_line("\nCompiler, from the last build");
    }
    for source in &plan.sources {
        print_line(&format!("  {}", source.file));
        if calls {
            print_line(&format!("    {}", source.command));
        }
    }
    if let Some(link) = &plan.link {
        print_line(&format!("\nLinker, from the last build\n  {link}"));
    }
    if !calls && !plan.sources.is_empty() {
        print_line("\nFor the full compiler call of a file: blinkwright build-plan <file>");
    }
    for note in &plan.notes {
        print_line(&format!("\n{note}"));
    }
}

/// Such as `flash +128 B, RAM ±0 since commit 1234abcd, “Add the display”`.
fn cost_text(cost: &versions::Cost) -> String {
    use project::size::difference;
    format!(
        "flash {}, RAM {} since commit {}, “{}”",
        difference(cost.flash),
        difference(cost.ram),
        cost.short(),
        cost.subject
    )
}

fn print_changes(changes: &versions::Changes) {
    let branch = changes.branch.as_deref().unwrap_or("no branch");
    let server = match (changes.ahead, changes.behind) {
        (Some(ahead), Some(behind)) if ahead + behind > 0 => {
            format!(" · {ahead} to push, {behind} to pull")
        }
        _ => String::new(),
    };
    print_line(&format!("On {branch}{server}"));
    if let Some(operation) = changes.unfinished {
        print_line(&format!("{operation} is not finished"));
    }
    if changes.files.is_empty() {
        print_line("No changes since the last commit");
    }
    for file in &changes.files {
        let lines = match (file.added, file.removed) {
            (Some(added), Some(removed)) => format!("+{added} −{removed}"),
            _ => String::new(),
        };
        let from = file.from.as_ref().map(|from| format!("   was {from}"));
        let from = from.unwrap_or_default();
        let by = if file.generated { "   by CubeMX" } else { "" };
        print_line(&format!(
            "{}  {lines:<12} {}{from}{by}",
            file.letter, file.path
        ));
    }
    for lost in &changes.lost {
        let path = lost.path.display();
        print_line(&match &lost.section {
            Some(section) => format!("CubeMX removed USER CODE {section} from {path}:"),
            None => format!("CubeMX removed code outside of USER CODE from {path}:"),
        });
        for line in lost.code.lines() {
            print_line(&format!("    {line}"));
        }
    }
    for submodule in &changes.submodules {
        let problem = match submodule.problem {
            "missing" => "is not here yet",
            _ => "is at another commit than the project expects",
        };
        print_line(&format!("Submodule {} {problem}", submodule.path));
    }
    if let Some(cost) = &changes.cost {
        print_line(&format!("\nLast build: {}", cost_text(cost)));
    }
}

fn print_stack(report: &project::stack::Report) {
    use project::size::bytes;
    for entry in &report.entries {
        let kind = entry.kind.label().to_lowercase();
        print_line(&format!("{:>10}  {} ({kind})", entry.size(), entry.name));
        // The rest is in the window and in the JSON output.
        if entry.path.len() > 1 {
            let calls = entry.path.iter();
            let calls = calls.map(|call| format!("{} {}", call.function, bytes(call.bytes)));
            print_line(&format!(
                "{:12}{}",
                "",
                calls.collect::<Vec<_>>().join(" → ")
            ));
        }
        if !entry.at_least.is_empty() {
            print_line(&format!("{:12}at least: {}", "", entry.reasons()));
        }
    }
    print_line(&format!("\n{}", report.frame_text()));
    if let Some(reserved) = report.reserved {
        print_line(&format!("The linker script keeps {}.", bytes(reserved)));
    }
}

fn print_size(report: &project::size::Report, folder: &Path, cost: Option<&versions::Cost>) {
    use project::size::bytes;
    let program = &report.program;
    let program = program.strip_prefix(folder).unwrap_or(program);
    print_line(&program.display().to_string());
    print_line(&format!(
        "Flash {} · RAM {} before the program runs",
        bytes(report.flash),
        bytes(report.ram)
    ));
    if let Some(cost) = cost {
        print_line(&format!("Changed: {}", cost_text(cost)));
    }
    if !report.regions.is_empty() {
        print_line(&format!(
            "\n{:<18} {:>10} {:>10} {:>10} {:>7}",
            "Region", "Used", "Free", "Size", "Full"
        ));
    }
    for region in &report.regions {
        print_line(&format!(
            "{:<18} {:>10} {:>10} {:>10} {:>7}{}",
            region.name,
            bytes(region.used),
            bytes(region.free),
            bytes(region.length),
            region.percent(),
            if region.reserved > 0 {
                format!("   {} reserved", bytes(region.reserved))
            } else {
                String::new()
            }
        ));
    }
    if !report.files.is_empty() {
        print_line(&format!("\n{:>10} {:>10}   Largest files", "Flash", "RAM"));
    }
    for file in &report.files {
        print_line(&format!(
            "{:>10} {:>10}   {}",
            bytes(file.flash),
            bytes(file.ram),
            file.name
        ));
    }
    if !report.symbols.is_empty() {
        print_line(&format!(
            "\n{:>10} {:<10}   Largest symbols",
            "Size", "Kind"
        ));
    }
    for symbol in &report.symbols {
        let file = symbol.file.as_deref().map(|f| format!("   {f}"));
        print_line(&format!(
            "{:>10} {:<10}   {}{}",
            bytes(symbol.size),
            symbol.kind.label(),
            symbol.name,
            file.unwrap_or_default()
        ));
    }
    if let Some(note) = &report.note {
        print_line(&format!("\n{note}"));
    }
}

/// Returns false if the command worked but its result is a failure, such as a
/// build with errors.
fn run(arguments: Arguments) -> Result<bool> {
    let start = match arguments.project {
        Some(folder) => folder,
        None => env::current_dir().map_err(|error| error.to_string())?,
    };
    let start =
        dunce::canonicalize(&start).map_err(|error| format!("{}: {error}", start.display()))?;
    let folder = project::find_folder(&start);
    let json = arguments.json;
    let (install_board, accepted) = match &arguments.command {
        Command::Install {
            board,
            accept_licence,
            ..
        } => (board.is_some(), *accept_licence),
        _ => (false, false),
    };
    match arguments.command {
        Command::Hooks {
            before,
            after,
            clear,
        } => {
            use settings::hooks::Hooks;
            let mut hooks = if clear {
                Hooks::default()
            } else {
                Hooks::load(&folder).map_err(|e| e.to_string())?
            };
            if let Some(text) = &before {
                hooks.before = Hooks::parse(text)?;
            }
            if let Some(text) = &after {
                hooks.after = Hooks::parse(text)?;
            }
            if clear || before.is_some() || after.is_some() {
                hooks.save(&folder).map_err(|e| e.to_string())?;
            }
            print_json(&hooks);
            Ok(true)
        }
        Command::Preview {
            address,
            file,
            region,
            reserve,
            heap_stack,
            place,
            split_ram,
            section,
            remove_section,
            compiler,
            set_aside,
            resize,
            give_back,
            compare,
        } => {
            use project::linker::arrange;
            let path = start.join(file);
            let text = project::preview::read(&path)?;
            if let Some(address) = address {
                let record = project::hex::find(&text, address)?;
                if json {
                    print_json(&record);
                } else {
                    let line = text.lines().nth(record.line - 1).unwrap_or_default();
                    print_line(&format!(
                        "Line {}   {}\n{line}",
                        record.line, record.meaning
                    ));
                }
                return Ok(true);
            }
            let draft = if let Some(json) = compiler {
                Some(project::compiler::patch(
                    &path,
                    &text,
                    serde_json::from_str(&json)
                        .map_err(|e| format!("Check the JSON options. {e}"))?,
                )?)
            } else if let [region, name, size, side] = set_aside.as_slice() {
                let size = arrange::size(size)?;
                let side = arrange::Side::parse(side)?;
                Some(arrange::set_aside(&path, &text, region, name, size, side)?)
            } else if let [name, size] = resize.as_slice() {
                Some(arrange::resize(&path, &text, name, arrange::size(size)?)?)
            } else if let Some(name) = give_back {
                Some(arrange::give_back(&path, &text, &name)?)
            } else if let [name, region] = section.as_slice() {
                Some(project::linker::custom::draft(
                    &path,
                    &text,
                    name,
                    Some(region),
                )?)
            } else if let Some(name) = remove_section {
                Some(project::linker::custom::draft(&path, &text, &name, None)?)
            } else if let [data, bss] = place.as_slice() {
                Some(project::linker::ram::place(&path, &text, data, bss)?)
            } else if let [name, length] = split_ram.as_slice() {
                Some(project::linker::ram::split(&path, &text, name, length)?)
            } else if let [heap, stack] = heap_stack.as_slice() {
                Some(project::linker::ram::draft(&path, &text, heap, stack)?)
            } else if let [name, origin, length] = region.as_slice() {
                Some(project::preview::linker_draft(
                    &path, &text, name, origin, length,
                )?)
            } else if let [name, origin, length] = reserve.as_slice() {
                Some(project::preview::reserve_draft(
                    &path, &text, name, origin, length,
                )?)
            } else {
                None
            };
            if let Some(edited) = draft {
                if json {
                    print_json(&edited)
                } else {
                    print!("{edited}");
                }
            } else {
                let compared = compare.is_some();
                let blocks = if let Some(after) = compare {
                    project::preview::compare_maps(&path, &text, &start.join(after))?
                } else {
                    project::preview::blocks(&path, &text)?
                };
                if json {
                    print_json(&blocks)
                } else if compared && blocks.is_empty() {
                    print_line("No output section or memory region changes.");
                } else {
                    for block in blocks {
                        print_line(&block.label());
                    }
                }
            }
            Ok(true)
        }
        Command::Changes => {
            let changes = versions::changes(&folder)?;
            if json {
                print_json(&changes);
            } else {
                print_changes(&changes);
            }
            Ok(true)
        }
        Command::Size {
            file,
            top,
            stack: true,
        } => {
            let mut report = match file {
                Some(file) => project::stack::read(&start.join(file))?,
                None => project::stack::for_project(&folder)?,
            };
            report
                .entries
                .truncate(top.unwrap_or(if json { usize::MAX } else { 10 }));
            if json {
                print_json(&report);
            } else {
                print_stack(&report);
            }
            Ok(true)
        }
        Command::Size { file, top, .. } => {
            let mut report = match file {
                Some(file) => project::size::read(&start.join(file))?,
                None => project::size::for_project(&folder)?,
            };
            if let Some(count) = top.or((!json).then_some(10)) {
                report.files.truncate(count);
                report.symbols.truncate(count);
            }
            // Without Git or an earlier build there is nothing to compare.
            let cost = versions::cost(&folder, &report).ok().flatten();
            if json {
                let mut value = serde_json::to_value(&report).expect("valid JSON");
                value["since_commit"] = serde_json::to_value(cost).expect("valid JSON");
                print_json(&value);
            } else {
                print_size(&report, &folder, cost.as_ref());
            }
            Ok(true)
        }
        Command::Export {
            files,
            fill,
            program,
        } => {
            use project::export::{Image, suggested};
            let image = match program {
                Some(program) => Image::read(&[start.join(program)])?,
                None => Image::for_project(&folder)?,
            };
            let files: Vec<_> = if files.is_empty() {
                vec![suggested(&folder)]
            } else {
                files.into_iter().map(|file| start.join(file)).collect()
            };
            let fill = if fill == "00" { 0 } else { 0xff };
            let written = image.write(&files, fill)?;
            if json {
                print_json(&written);
            } else {
                print_exports(&image, &written, &start);
            }
            Ok(true)
        }
        Command::Analyze { misra, files } => {
            let rules = match misra {
                true => client::analysis::Rules::Misra,
                false => client::analysis::Rules::Mistakes,
            };
            let files: Vec<_> = files.iter().map(|file| start.join(file)).collect();
            let report = client::analysis::run(&folder, &files, rules, &|| false)?;
            if json {
                print_json(&report);
            } else {
                print_analysis(&report);
            }
            Ok(report.findings.is_empty() && report.unread.is_empty())
        }
        Command::Misra {
            check,
            profile,
            edition,
            on,
            off,
        } => {
            let change = client::analysis::MisraChange {
                check,
                profile,
                edition,
                on,
                off,
            };
            let wanted = client::analysis::choose_misra(&folder, &change)?;
            let rules = client::analysis::misra_rules(&wanted);
            if json {
                print_json(&serde_json::json!({
                    "check": wanted.wants_misra(), "profile": wanted.misra_profile,
                    "edition": wanted.misra, "rules": rules,
                }));
            } else {
                print_misra_rules(&wanted, &rules);
            }
            Ok(true)
        }
        Command::BuildPlan { file } => {
            let mut plan = client::build_plan::for_project(&folder)?;
            if let Some(file) = &file {
                plan.sources.retain(|source| source.file.contains(file));
                if plan.sources.is_empty() {
                    return Err(format!(
                        "The last build compiled no file with `{file}` in its path. Run build-plan without it to see all files."
                    ));
                }
            }
            if json {
                print_json(&plan);
            } else {
                print_plan(&plan, file.is_some());
            }
            Ok(true)
        }
        Command::Bytes {
            file,
            offset,
            find,
            compare,
        } => {
            let path = start.join(file);
            if let Some(pattern) = find {
                let result =
                    project::bytes::search(&path, offset, &project::bytes::pattern(&pattern)?)?;
                if json {
                    print_json(&result);
                } else {
                    match result.found {
                        Some(found) => print_line(&format!("Found at {found:#X}")),
                        None => print_line("No match in this range."),
                    }
                    if let Some(next) = result.next_offset {
                        print_line(&format!("Continue from {next:#X}"));
                    }
                }
            } else if let Some(other) = compare {
                let result = project::bytes::compare(&path, &start.join(other), offset)?;
                if json {
                    print_json(&result);
                } else {
                    print_line(&format!(
                        "{} differences in this page · {} bytes before, {} after",
                        result.differences.len(),
                        result.before.size,
                        result.after.size
                    ));
                    print_line("Offset    Before After");
                    for difference in result.differences {
                        print_line(&difference.line());
                    }
                }
            } else {
                let page = project::bytes::read(&path, offset)?;
                if json {
                    print_json(&page);
                } else {
                    print_line(&format!("{} bytes", page.size));
                    for line in page.lines() {
                        print_line(&line);
                    }
                }
            }
            Ok(true)
        }
        Command::FindTarget => {
            let found = client::find_targets()?;
            if json {
                print_json(&found);
            } else {
                print_line(&output::found_targets(&found));
            }
            Ok(found.iter().any(client::FoundTarget::is_known))
        }
        Command::AllowLongPaths => {
            tools::allow_long_paths().map_err(|why| why.to_string())?;
            if json {
                print_json(&serde_json::json!({ "allowed": true }));
            } else {
                print_line("Windows allows long paths. Build the project again.");
            }
            Ok(true)
        }
        Command::Drivers {
            family: Some(family),
            install,
            ..
        } => {
            family_drivers(&family, install, json)?;
            Ok(true)
        }
        Command::Drivers { version: None, .. } => {
            let found = client::drivers::versions(&folder)?;
            if json {
                print_json(&found);
            } else {
                print_line(&output::drivers(&found));
            }
            Ok(true)
        }
        Command::Drivers {
            version: Some(version),
            ..
        } => {
            let done = client::drivers::change(&folder, &version, |_, _| true)?;
            if json {
                print_json(&done);
            } else {
                print_line(&output::changed_drivers(&done));
            }
            Ok(true)
        }
        Command::CubeMx { generate: true, .. } => {
            let done = client::cubemx::generate(&start, &|| false)?;
            if json {
                print_json(&done);
            } else {
                print_generated(&done);
            }
            Ok(true)
        }
        Command::CubeMx { open: true, .. } => {
            let file = client::cubemx::open(&start)?;
            if json {
                print_json(&serde_json::json!({ "opened": file }));
            } else {
                print_line(&format!("Opened {file} in STM32CubeMX"));
            }
            Ok(true)
        }
        Command::CubeMx { import, .. } => {
            let info = match import {
                Some(chip) => project::cubemx::import(&start, &chip)?,
                None => project::cubemx::inspect(&start)?
                    .ok_or("Open the folder containing the CubeMX .ioc file, or the CMake project of STM32CubeMX2.")?,
            };
            if json {
                print_json(&info);
            } else {
                print_line(&format!("{} · {}", info.file, info.chip));
                let next = match (&info.build_command, &info.export) {
                    (Some(command), _) => command.clone(),
                    (None, Some(export)) => {
                        format!("The CMake project is in {export}. Use that folder.")
                    }
                    _ => "Generate the CMake project in CubeMX before importing.".into(),
                };
                print_line(&next);
                if info.configured {
                    print_line("This folder has blinkwright.toml.");
                } else if info.build_command.is_some() {
                    print_line(&format!(
                        "To import, run blinkwright cubemx --import {}",
                        info.chip
                    ));
                }
            }
            Ok(true)
        }
        Command::Import {
            file,
            configuration,
            chip,
            debug_only,
            write,
        } => {
            let found = project::import::inspect(&start)?;
            let names: Vec<_> = found.iter().map(|one| one.configuration.clone()).collect();
            let (file, configuration) = (file.as_deref(), configuration.as_deref());
            let mut one = project::import::choose(found, file, configuration)?;
            if debug_only {
                one = one.debug_only();
            }
            let plan = project::import::plan(&start, &one, chip.as_deref());
            if write {
                project::import::apply(&start, plan.as_ref().map_err(String::clone)?)?;
            }
            if json {
                let (plan, problem) = match plan {
                    Ok(plan) => (Some(plan), None),
                    Err(problem) => (None, Some(problem)),
                };
                print_json(&serde_json::json!({
                    "project": one, "plan": plan, "problem": problem, "written": write,
                }));
            } else {
                print_line(&output::import(&one, &names, &plan, write));
            }
            Ok(true)
        }
        Command::Starters {
            chips: Some(search),
            ..
        } => {
            let chips = project::find_cube_chips(&search);
            if json {
                print_json(&chips);
                return Ok(true);
            }
            for chip in &chips {
                let asks = if chip.asks {
                    " · only in its window"
                } else {
                    ""
                };
                print_line(&format!(
                    "{:<20} {:<10} {} · {}{asks}",
                    if chip.board.is_empty() {
                        &chip.reference
                    } else {
                        &chip.board
                    },
                    chip.package,
                    chip.hardware(),
                    chip.tool.name()
                ));
            }
            if chips.is_empty() && !Tool::CubeMx.is_for_this_system() {
                return Err(
                    "STM32CubeMX is not available for Linux on Arm. Look for a starter without \
                     it: `blinkwright starters --hal G071`"
                        .into(),
                );
            }
            if chips.is_empty() {
                return Err(format!(
                    "No chip or board of an installed STM32CubeMX has {search} in its name. See \
                     `blinkwright doctor`."
                ));
            }
            Ok(true)
        }
        Command::Starters {
            hal: Some(words), ..
        } => {
            let starters = project::find_hal_starters(&words);
            if json {
                print_json(&starters);
                return Ok(true);
            }
            for starter in &starters {
                print_line(&format!("{:<28} {}", starter.id, starter.hardware()));
            }
            if starters.is_empty() {
                return Err(format!(
                    "No STM32 or board of ST with {words} in its name. Try fewer letters, such as G071. Chips \
                     with two Cortex-M cores or without flash need STM32CubeMX."
                ));
            }
            Ok(true)
        }
        Command::Starters {
            find: Some(words), ..
        } => {
            let boards = client::setup::find_boards(&start, &words);
            if json {
                print_json(&boards);
                return Ok(true);
            }
            for board in &boards {
                let (name, framework) = (&board.name, board.framework);
                print_line(&format!("{:<44} {framework:<10} {name}", board.id));
            }
            if boards.is_empty() {
                let more = match Tool::CubeMx.is_for_this_system() {
                    true => " More chips of ST are in STM32CubeMX: `blinkwright starters --chips`",
                    false => "",
                };
                return Err(format!(
                    "No chip or board fits {words}. Try fewer letters.{more}"
                ));
            }
            Ok(true)
        }
        Command::Starters {
            zephyr: Some(words),
            ..
        } => {
            let boards = client::setup::find_zephyr_boards(&start, &words);
            if json {
                print_json(&boards);
                return Ok(true);
            }
            for board in &boards {
                let blink = if board.has_led { " · --blink" } else { "" };
                let missing = match board.to_install {
                    true => " · its SDK is not installed yet",
                    false => "",
                };
                let hardware = board.hardware();
                print_line(&format!("{:<44} {hardware}{blink}{missing}", board.id));
            }
            if boards.is_empty() {
                return Err(format!(
                    "No board of Zephyr or of the nRF Connect SDK fits {words}. Try fewer letters."
                ));
            }
            Ok(true)
        }
        Command::Starters {
            samples: Some(words),
            for_board,
            ..
        } => {
            let samples = client::samples::find(&start, &for_board, &words);
            if json {
                print_json(&samples);
                return Ok(true);
            }
            for sample in &samples {
                let mark = if sample.knows_board { "*" } else { " " };
                print_line(&format!("{mark} {:<56} {}", sample.id, sample.name));
            }
            if samples.is_empty() {
                return Err(format!("No sample fits {words}. Try fewer letters."));
            }
            Ok(true)
        }
        Command::Starters {
            board: Some(board), ..
        }
        | Command::Install {
            board: Some(board), ..
        } => {
            let target = client::setup::target(&start, &board)?;
            if install_board {
                let command = format!("blinkwright install --board {board}");
                let place = || target.place(&start);
                install_checks(place, accepted, &command, || target.check(&start))?;
            }
            let checks = target.check(&start);
            if json {
                print_json(&checks)
            } else {
                print_line(&match &target {
                    client::setup::Target::Starter(starter) => starter.label.to_owned(),
                    client::setup::Target::Zephyr(board) => board.hardware(),
                });
                for check in checks {
                    print_line(&check.summary());
                    if let Some(help) = check.instructions {
                        print_line(&format!("  {help}"));
                    }
                    if check.setup.is_some() {
                        print_line(&format!("  blinkwright install --board {board}"));
                    } else if !check.found {
                        print_line(&format!("  {}", check.install.unwrap_or(check.website)));
                    }
                }
            }
            Ok(true)
        }
        Command::Starters { board: None, .. } => {
            if json {
                print_json(&project::STARTERS);
            } else {
                for entry in project::STARTERS {
                    print_line(&format!(
                        "{:<22} {} ({})",
                        entry.id, entry.label, entry.tools
                    ));
                }
                let count = client::setup::find_boards(&start, "").len();
                print_line(&format!(
                    "\nAnd all others, {count} together. Find yours with \
                     `blinkwright starters --find nrf54l15`"
                ));
            }
            Ok(true)
        }
        Command::New {
            name,
            sample: Some(sample),
            zephyr_board,
            git,
            ..
        } => {
            let sample = client::samples::get(&start, &zephyr_board, &sample)?;
            let folder = client::samples::create(&start, &name, &sample, &zephyr_board)?;
            let note = git.then(|| versions::start_project(&folder)).flatten();
            if json {
                print_json(
                    &serde_json::json!({"folder": folder, "sample": sample, "git_note": note}),
                );
            } else {
                print_line(&format!(
                    "Created {}\nBuilds with {}",
                    folder.display(),
                    tools::zephyr_name(&sample.version)
                ));
                if let Some(note) = note {
                    print_line(&note);
                }
            }
            Ok(true)
        }
        Command::New {
            name,
            chip: Some(chip),
            git,
            ..
        } => {
            let chip = project::cube_chip(&chip)?;
            let steps = StepsOfCube {
                program: chip.tool.name(),
                is_quiet: json,
            };
            let created = client::cubemx::create(&start, &name, &chip, &steps)?;
            let note = git
                .then(|| versions::start_project(&created.folder))
                .flatten();
            if json {
                print_json(&serde_json::json!({
                    "folder": created.folder, "project": created.project, "chip": chip,
                    "note": created.note, "git_note": note,
                }));
            } else {
                print_line(&format!("Created {}", created.project.display()));
                for note in created.note.into_iter().chain(note) {
                    print_line(&note);
                }
            }
            Ok(true)
        }
        Command::New {
            name,
            board,
            chip: None,
            sample: None,
            zephyr_board,
            sdk,
            drivers,
            blink,
            light,
            probe,
            release,
            analyze,
            optimization,
            defines,
            git,
        } => {
            let mut options = project::Creation {
                zephyr_board,
                zephyr: sdk,
                drivers,
                blink,
                probe,
                release,
                analyze,
                optimization,
                defines,
                light,
            };
            let board = board.ok_or("Name a board with --board or a chip with --chip.")?;
            let target = client::setup::target(&start, &board)?;
            let entry = target.complete(&start, &mut options)?;
            let path = options.create(&start, &name, entry.id)?;
            // The project is there, so a problem with Git is only a note.
            let note = git.then(|| versions::start_project(&path)).flatten();
            if json {
                print_json(&serde_json::json!({"folder":path,"starter":entry,"git_note":note}));
            } else {
                print_line(&format!(
                    "Created {}\nRequired tools: {}",
                    path.display(),
                    entry.tools
                ));
                if !options.zephyr.is_empty() {
                    let name = tools::zephyr_name(&options.zephyr);
                    print_line(&format!("Builds with {name}"));
                }
                let is_missing = match options.drivers.is_empty() {
                    true => target.check(&start).iter().any(|check| check.is_missing()),
                    false => client::needs::inspect(&path, None)
                        .missing()
                        .next()
                        .is_some(),
                };
                if is_missing {
                    let command = format!("blinkwright -C {name} needs --install");
                    print_line(&format!("Something is not installed yet: {command}"));
                }
                if let Some(note) = note {
                    print_line(&note);
                }
            }
            Ok(true)
        }
        Command::Sdk { command } => {
            sdk(&folder, command, json)?;
            Ok(true)
        }
        Command::Update { install } => {
            update(install, json)?;
            Ok(true)
        }
        Command::Packages { command } => {
            packages(command, json)?;
            Ok(true)
        }
        Command::Archives { command } => {
            use arguments::ArchiveCommand::*;
            use tools::archives::{self, Action};
            let (action, id, parent) = match command {
                Some(Save { id, folder }) => (Action::Save, id, folder),
                Some(Check { id, folder }) => (Action::Check, id, folder),
                Some(Install { id, folder }) => (Action::Install, id, folder),
                None => {
                    let catalog = archives::catalog();
                    if json {
                        print_json(catalog);
                    } else {
                        for package in &catalog.packages {
                            print_line(&format!(
                                "{:<30} {:>12} bytes  {}",
                                package.id,
                                package.bytes,
                                package.tool.name()
                            ));
                        }
                    }
                    return Ok(true);
                }
            };
            let path = archives::run(action, &id, &parent, |_| true)
                .map_err(|why| format!("{id}: {why}"))?;
            if json {
                print_json(&serde_json::json!({"id": id, "path": path}));
            } else {
                let verb = match action {
                    Action::Save => "Saved",
                    Action::Check => "Verified",
                    Action::Install => "Installed",
                };
                print_line(&format!("{verb} {id} in {}", path.display()));
            }
            Ok(true)
        }
        Command::Lock { action } => {
            use arguments::LockAction;
            use client::lock::Action;
            let action = match action {
                LockAction::Check => Action::Check,
                LockAction::Save => Action::Save,
                LockAction::Cache => Action::Cache,
                LockAction::Restore => Action::Restore,
                LockAction::Pause => Action::Pause,
                LockAction::Resume => Action::Resume,
            };
            let report = client::lock::run(&folder, action)?;
            if json {
                print_json(&report);
            } else {
                print_line(&report.message);
            }
            Ok(true)
        }
        Command::Needs {
            install,
            accept_licence,
        } => needs(&folder, install, accept_licence, json),
        Command::NewBoard {
            name,
            from,
            chip,
            title,
            keep_board,
            wiring,
        } => {
            let start = match (from, chip) {
                (Some(board), _) => client::board::Start::Board(board),
                (None, chip) => {
                    client::board::Start::Chip(chip.unwrap_or_default(), read_wiring(&wiring)?)
                }
            };
            let created = client::board::create(&folder, &start, &name, &title, !keep_board)?;
            if json {
                print_json(&created);
            } else {
                print_line(&format!(
                    "Created {} in {}",
                    created.board,
                    created.folder.display()
                ));
                for file in &created.files {
                    print_line(&format!("  {file}"));
                }
            }
            Ok(true)
        }
        Command::Doctor => {
            doctor(&folder, json);
            Ok(true)
        }
        Command::Init {
            chip,
            board,
            probe,
            interface,
            speed,
            port,
            baud,
            format,
            build,
            program,
        } => {
            let interface = interface.map(|interface| match interface {
                arguments::Interface::Swd => Interface::Swd,
                arguments::Interface::Jtag => Interface::Jtag,
            });
            let choices = Choices {
                chip,
                board,
                probe,
                interface,
                speed_khz: speed,
                port,
                baud,
                format,
                program,
                build,
            };
            init(&folder, choices, json)
        }
        Command::Guide { topic } => assistants::guide(topic, json),
        Command::Skill { command } => assistants::skill(command, json),
        Command::AddToPath => assistants::add_to_path(json),
        Command::Install {
            tools, board: None, ..
        } => {
            install(tools.into_iter().map(Tool::from).collect(), accepted, json)?;
            Ok(true)
        }
        Command::Mcp { allow } => {
            let input = std::io::BufReader::new(std::io::stdin());
            // A skill of an older version would teach what is no longer true.
            ::assistants::skill::renew();
            mcp::serve(&folder, allow.into(), input, &mut std::io::stdout())
                .map_err(|error| error.to_string())?;
            Ok(true)
        }
        command => {
            let (sender, events) = channel();
            let client = Client::connect_buffered(&folder, move |event| drop(sender.send(event)))
                .map_err(|error| format!("cannot reach the engine: {error}"))?;
            client.introduce(output::OWN_NAME);
            Session {
                folder,
                json,
                client,
                events,
            }
            .run(command)
        }
    }
}

/// All tools, with the places of those that are there.
fn find_tools() -> [(Tool, Option<PathBuf>); Tool::ALL.len()] {
    let settings = settings::folder().map(|folder| folder.join("settings.toml"));
    let settings = settings.and_then(|path| Settings::load(&path).ok());
    let chosen = settings.unwrap_or_default().tools;
    Tool::ALL.map(|tool| (tool, tools::find(tool, tools::chosen(tool, &chosen))))
}

fn packages(command: Option<PackagesCommand>, json: bool) -> Result<()> {
    use client::{
        lately,
        packages::{list, size_name},
    };
    if let Some(PackagesCommand::Remove { id }) = command {
        let found = list(false, &lately::folders())
            .into_iter()
            .find(|one| one.package.id == id);
        tools::remove_package(&id).map_err(|why| why.to_string())?;
        if json {
            print_json(&serde_json::json!({ "removed": id }));
            return Ok(());
        }
        print_line(&format!("Removed {id}"));
        for project in found.map(|one| one.projects).unwrap_or_default() {
            print_line(&format!("  {} asks for it", project.display()));
        }
        return Ok(());
    }
    let list = list(true, &lately::folders());
    if json {
        print_json(&list);
        return Ok(());
    }
    let (own, others): (Vec<_>, Vec<_>) = list.iter().partition(|one| one.package.managed);
    let total = own.iter().filter_map(|one| one.package.size).sum();
    print_line(&format!("Installed by Blinkwright: {}", size_name(total)));
    for one in own {
        let (package, size) = (&one.package, one.package.size.unwrap_or_default());
        let mark = if package.used { "*" } else { " " };
        let title = package.title();
        print_line(&format!(
            "{mark} {:<24} {:>8}  {title}",
            package.id,
            size_name(size)
        ));
        for project in &one.projects {
            print_line(&format!("    {} asks for it", project.display()));
        }
    }
    if !others.is_empty() {
        print_line("From other programs, which also remove them:");
    }
    for one in others {
        let (package, size) = (&one.package, one.package.size.unwrap_or_default());
        let mark = if package.used { "*" } else { " " };
        let (title, folder) = (package.title(), package.folder.display());
        print_line(&format!(
            "{mark} {title:<24} {:>8}  {folder}",
            size_name(size)
        ));
    }
    print_line("\n* is in use. Delete one with `blinkwright packages remove <id>`");
    Ok(())
}

/// Shows the parts that the project needs. False if one for the build is missing.
fn needs(folder: &Path, wants_install: bool, accepted: bool, json: bool) -> Result<bool> {
    if wants_install {
        let command = "blinkwright needs --install";
        let checks = || client::needs::needs(folder).checks;
        install_checks(|| folder.to_owned(), accepted, command, checks)?;
    }
    let needs = client::needs::needs(folder);
    let is_complete = needs.missing().next().is_none();
    if json {
        print_json(&needs);
        return Ok(is_complete);
    }
    if needs.made_with.is_empty() {
        return Err(format!(
            "{} is no project that Blinkwright knows. Open the folder with its CMakeLists.txt, \
             makefile or project file.",
            folder.display()
        ));
    }
    print_line(&format!("Made with {}", needs.made_with));
    for check in &needs.checks {
        print_line(&check.summary());
        if !check.found
            && let Some(help) = check.instructions
        {
            print_line(&format!("  {help}"));
        }
        if !check.found && check.package.is_none() && check.setup.is_none() {
            print_line(&format!("  {}", check.website));
        }
    }
    if let Some(first) = &needs.first {
        print_line(&format!("\n{first}"));
        if let Some(command) = needs.first_command {
            print_line(&format!("  {command}"));
        }
    }
    if needs.can_install() {
        print_line("\nInstall what is missing with `blinkwright needs --install`");
    }
    Ok(is_complete)
}

/// Some needs are only known after others were installed, such as the modules
/// of a Zephyr that was not there.
fn install_checks(
    place: impl Fn() -> PathBuf,
    accepted: bool,
    command: &str,
    checks: impl Fn() -> Vec<client::setup::Check>,
) -> Result<()> {
    let mut tried = Vec::new();
    loop {
        let checks = checks();
        let packages = checks.iter().filter_map(|check| check.package).collect();
        let mut is_done = true;
        for package in client::setup::in_order(packages) {
            if tried.contains(&package.id.to_owned()) {
                continue;
            }
            tried.push(package.id.to_owned());
            if let Some(licence) = package.licence.filter(|_| !accepted) {
                eprintln!(
                    "{} was not installed. If you accept its licence ({licence}): \
                     {command} --accept-licence",
                    package.tool.name()
                );
                continue;
            }
            if let Some(why) = client::setup::needs_the_user(package.tool) {
                eprintln!("{why}");
                continue;
            }
            is_done = false;
            let size = tools::download(package.tool).map_or(1, |download| download.size.max(1));
            let result = with_percent(package.tool.name(), |show| {
                tools::install(package.tool, accepted, |bytes| {
                    show(Some(bytes * 100 / size));
                    true
                })
            });
            result.map_err(|why| format!("{}: {why}", package.tool.name()))?;
        }
        for setup in checks.into_iter().filter_map(|check| check.setup) {
            let name = setup.name();
            if tried.contains(&name) {
                continue;
            }
            is_done = false;
            with_percent(&name, |show| {
                setup.install(&place(), |percent| {
                    show(percent);
                    true
                })
            })?;
            tried.push(name);
        }
        if is_done {
            return Ok(());
        }
    }
}

/// Tells what is installed now, and how far it is if somebody looks.
fn with_percent<T>(name: &str, work: impl FnOnce(&(dyn Fn(Option<u64>) + Sync)) -> T) -> T {
    let is_seen = std::io::stderr().is_terminal();
    eprintln!("Installing {name}");
    // Above 100 nothing was shown yet.
    let shown = AtomicU64::new(u64::MAX);
    let result = work(&|percent| {
        let Some(percent) = percent.map(|percent| percent.min(100)).filter(|_| is_seen) else {
            return;
        };
        if shown.swap(percent, Ordering::Relaxed) != percent {
            eprint!("\r{percent}%");
        }
    });
    if shown.into_inner() <= 100 {
        eprintln!();
    }
    result
}

/// The versions of ST's drivers for new projects.
fn family_drivers(family: &str, install: Option<String>, json: bool) -> Result<()> {
    let family = family.to_ascii_uppercase();
    let package = tools::cube_package(&family).ok_or_else(|| {
        let all: Vec<_> = tools::all_cubes().map(|package| package.family).collect();
        format!(
            "Blinkwright has no family {family}. Choose one of these: {}.",
            all.join(", ")
        )
    })?;
    let Some(version) = install else {
        let versions = tools::cube_versions(&family).map_err(|why| why.to_string())?;
        if json {
            print_json(&serde_json::json!({
                "family": family, "recommended": package.version, "versions": versions
            }));
            return Ok(());
        }
        for version in &versions {
            let mark = match version == package.version {
                true => "  recommended",
                false => "",
            };
            print_line(&format!("{version}{mark}"));
        }
        return Ok(());
    };
    client::drivers::check_version(&family, &version)?;
    let name = format!("{} {version}", package.name);
    let place = with_percent(&name, |show| {
        tools::install_own_cube(&family, &version, |bytes, all| {
            show(Some(bytes * 100 / all.max(1)));
            true
        })
    });
    let place = place.map_err(|why| format!("{name}: {why}"))?;
    if json {
        print_json(&serde_json::json!({"name": name, "folder": place}));
    } else {
        print_line(&format!("Installed in {}", place.display()));
    }
    Ok(())
}

fn sdk(folder: &Path, command: Option<SdkCommand>, json: bool) -> Result<()> {
    let versions = match command {
        None => client::sdk::versions(folder),
        Some(SdkCommand::Use { version }) => {
            let id = if version == "auto" { "" } else { &version };
            client::sdk::choose(folder, id)?
        }
        Some(SdkCommand::Install { version }) => {
            // Only numbers have always meant the nRF Connect SDK.
            let id = match version.trim_start_matches('v') {
                own if own.starts_with(|c: char| c.is_ascii_digit()) => format!("ncs-{own}"),
                _ => version,
            };
            let name = tools::zephyr_name(&id);
            tools::check_sdk(&id)?;
            let place = with_percent(&name, |show| {
                tools::install_project_sdk(folder, &id, |bytes| {
                    show(Some(bytes * 100 / tools::SDK_SIZE));
                    true
                })
            });
            let place = place.map_err(|why| format!("{name}: {why}"))?;
            if json {
                print_json(&serde_json::json!({"id": id, "folder": place}));
            } else {
                print_line(&format!("Installed in {}", place.display()));
                print_line(&format!("Use it with `blinkwright sdk use {id}`"));
            }
            return Ok(());
        }
    };
    if json {
        print_json(&versions);
        return Ok(());
    }
    for one in &versions.installed {
        let is_used = versions.used.as_ref() == Some(one);
        let mark = if is_used { "*" } else { " " };
        print_line(&format!("{mark} {:<16} {}", one.id, one.folder.display()));
    }
    for kind in ["ncs-", "zephyr-"] {
        let ids = versions.available.iter().filter(|id| id.starts_with(kind));
        let ids: Vec<_> = ids.map(String::as_str).collect();
        if !ids.is_empty() {
            print_line(&format!("  To install: {}", ids.join(" ")));
        }
    }
    if let (Some(wanted), None) = (&versions.wanted, &versions.used) {
        let name = tools::zephyr_name(wanted);
        print_line(&format!(
            "This project wants {name}, which is not installed."
        ));
    } else if let (None, Some(named)) = (&versions.wanted, &versions.named) {
        let name = tools::zephyr_name(named);
        print_line(&format!("The files of this project name {name}."));
    }
    Ok(())
}

/// Downloads these tools, or all that are missing.
fn install(mut wanted: Vec<Tool>, accepted: bool, json: bool) -> Result<()> {
    let chosen = !wanted.is_empty();
    if wanted.is_empty() {
        let missing = find_tools().into_iter().filter(|(_, path)| path.is_none());
        wanted = missing.map(|(tool, _)| tool).collect();
        wanted.retain(|tool| !tool.is_optional() && tools::download(*tool).is_some());
        if wanted.is_empty() && !json {
            print_line("nothing to download, see `blinkwright doctor`");
        }
    }
    let has_tools = || tools::find(Tool::PicoTools, None).is_some();
    if wanted.contains(&Tool::PicoSdk) && !wanted.contains(&Tool::PicoTools) && !has_tools() {
        wanted.push(Tool::PicoTools);
    }
    let mut installed = Vec::new();
    for tool in wanted {
        let name = tool.name();
        if let Some(why) = client::setup::needs_the_user(tool).filter(|_| !chosen) {
            eprintln!("{why}");
            continue;
        }
        let can_accept = !accepted && tools::download(tool).is_some();
        if let Some(licence) = tools::licence(tool).filter(|_| can_accept) {
            if chosen && !json {
                print_line(&tools::licence_text(tool).map_err(|error| error.to_string())?);
            }
            let next = format!(
                "{name} was not installed. If you accept its licence ({licence}): \
                 blinkwright install {} --accept-licence",
                tools::licensed_name(tool)
            );
            if chosen {
                return Err(next);
            }
            eprintln!("{next}");
            continue;
        }
        let size = tools::download(tool).map_or(0, |download| download.size);
        let mut shown = None;
        let path = tools::install(tool, accepted, |bytes| {
            let percent = bytes * 100 / size.max(1);
            if shown != Some(percent) && std::io::stderr().is_terminal() {
                eprint!("\r{name}: {percent}% of {} MB", size / 1_000_000);
                shown = Some(percent);
            }
            true
        });
        if shown.is_some() {
            eprintln!();
        }
        let path = path.map_err(|error| format!("{name}: {error}"))?;
        if !json {
            print_line(&format!("{name:<20} {}", path.display()));
        }
        installed.push(serde_json::json!({ "tool": tool, "name": name, "path": path }));
    }
    if json {
        print_json(&installed);
    }
    Ok(())
}

fn print_generated(done: &client::cubemx::Generated) {
    let count = done.changed.len();
    print_line(&format!(
        "CubeMX generated {} again in {:.0} s. Files that changed: {count}",
        done.file, done.seconds
    ));
    for name in &done.changed {
        print_line(&format!("  {name}"));
    }
    for name in &done.kept {
        print_line(&format!(
            "  {name} stayed as you changed it, and may be too old"
        ));
    }
    if count > 0 {
        print_line("See `blinkwright changes` for code of yours that is gone.");
    }
}

fn print_found(name: &str, version: Option<String>, path: Option<&Path>) {
    let untried = version.as_ref().and_then(|own| tools::untried(name, own));
    let version = version.unwrap_or_default();
    let path = path.unwrap_or(Path::new("")).display();
    print_line(&format!("{name:<20} {version:<10} {path}"));
    if let Some(note) = untried {
        print_line(&format!("{:<20} {note}", ""));
    }
}

fn read_wiring(given: &arguments::BoardWiring) -> Result<project::zephyr::board::Wiring, String> {
    let pin = |text: &Option<String>| text.as_deref().map(str::parse).transpose();
    Ok(project::zephyr::board::Wiring {
        console_tx: pin(&given.console_tx)?,
        console_rx: pin(&given.console_rx)?,
        led: pin(&given.led)?,
        led_is_high: given.led_high,
        button: pin(&given.button)?,
        crystal: given.crystal,
        converter: given.converter,
        bootloader: given.bootloader,
    })
}

fn doctor(folder: &Path, json: bool) {
    // Those below fit this project.
    let is_framework = |tool: Tool| matches!(tool, Tool::Zephyr | Tool::EspIdf);
    let found = find_tools().into_iter();
    let found = found.filter(|(tool, _)| tool.is_for_this_system() && !is_framework(*tool));
    let version = |tool, path: &Option<PathBuf>| tools::version(tool, path.as_deref()?);
    let zephyr = tools::zephyr_workspace(folder);
    let idf = tools::esp_idf().map(|idf| idf.folder);
    let zephyr_version = zephyr.as_ref().and_then(|z| tools::zephyr_version(z));
    let idf_version = idf.as_ref().and_then(|idf| tools::idf_version(idf));
    let frameworks = [
        ("Zephyr", zephyr, zephyr_version),
        ("ESP-IDF", idf, idf_version),
    ];
    // It comes with ESP-IDF, so nobody misses it alone.
    let openocd = tools::esp_idf().and_then(|idf| idf.openocd());
    let openocd = openocd.map(|(path, version)| (tools::OPENOCD, Some(path), Some(version)));
    let frameworks = frameworks.into_iter().chain(openocd);
    if json {
        let untried = |name: &str, version: &Option<String>| {
            version.as_ref().and_then(|own| tools::untried(name, own))
        };
        let tools = found.map(|(tool, path)| {
            let version = version(tool, &path);
            let note = untried(tool.name(), &version);
            serde_json::json!({
                "tool": tool, "name": tool.name(), "version": version, "path": path, "note": note
            })
        });
        let frameworks = frameworks.map(|(name, path, version)| {
            let note = untried(name, &version);
            serde_json::json!({ "name": name, "version": version, "path": path, "note": note })
        });
        return print_json(&tools.chain(frameworks).collect::<Vec<_>>());
    }
    for (tool, path) in found {
        match path {
            // There are many, and a project tells which one it needs.
            None if tool.is_cube_package() => {}
            Some(_) => {
                let version = version(tool, &path);
                print_found(tool.name(), version, path.as_deref());
            }
            None if tool.is_optional() && tools::download(tool).is_none() => print_line(&format!(
                "{:<20} not installed. {}. {}",
                tool.name(),
                tool.purpose(),
                tool.website()
            )),
            None if tool.is_optional() => print_line(&format!(
                "{:<20} not installed. {}. Get it with `blinkwright install {}`",
                tool.name(),
                tool.purpose(),
                match tool {
                    Tool::PicoSdk => "pico-sdk",
                    Tool::PicoTools => "pico-tools",
                    Tool::ZephyrCompilers => "zephyr-compilers",
                    Tool::EspEmulator => "esp-emulator",
                    Tool::ProbeRules => "probe-rules",
                    _ => "llvm",
                },
            )),
            None if tools::download(tool).is_some() => print_line(&format!(
                "{:<20} not found. {}. Get it with `blinkwright install{}`",
                tool.name(),
                tool.purpose(),
                // Without its name, nothing that asks for the password is installed.
                match tool.may_ask_for_password() {
                    true => " clangd",
                    false => "",
                },
            )),
            None => print_line(&format!(
                "{:<20} not found. {}. {}",
                tool.name(),
                tool.purpose(),
                tool.website()
            )),
        }
    }
    for (name, path, version) in frameworks {
        match path {
            Some(_) => print_found(name, version, path.as_deref()),
            None => print_line(&format!(
                "{name:<20} not found. Only for projects that use it. Get it with `blinkwright install {}`",
                name.to_lowercase()
            )),
        }
    }
}

fn init(folder: &Path, choices: Choices, json: bool) -> Result<bool> {
    let project = choices.save(folder).map_err(|error| error.to_string())?;
    if json {
        print_json(&project);
    } else {
        let file = folder.join(project::FILE_NAME);
        print_line(&format!(
            "{}: {}{}",
            file.display(),
            project.target.chip,
            project.target.board
        ));
    }
    Ok(true)
}

impl Session {
    fn call<R: Request>(&self, request: R) -> Result<R::Reply>
    where
        R::Reply: Send + 'static,
    {
        self.client
            .call(&request)
            .map_err(|failure| failure.message)
    }

    fn threads(&self, select: Option<String>) -> Result<()> {
        let list = self.call(GetThreads {})?;
        if let Some(name) = select {
            let wanted = name.strip_prefix("0x");
            let wanted = wanted.and_then(|digits| u32::from_str_radix(digits, 16).ok());
            let mut threads = list.threads.iter();
            let found = threads.find(|one| one.name == name || Some(one.id) == wanted);
            let id = match found {
                Some(thread) => Some(thread.id),
                None if name == "running" => None,
                None => return Err(format!("there is no thread `{name}`")),
            };
            self.call(SelectThread { id })?;
        }
        let list = self.call(GetThreads {})?;
        self.show(&list, output::threads);
        Ok(())
    }

    fn show<T: Serialize>(&self, value: &T, text: impl FnOnce(&T) -> String) {
        if self.json {
            print_json(value);
            return;
        }
        let text = text(value);
        if !text.is_empty() {
            print_line(&text);
        }
    }

    fn run(&self, command: Command) -> Result<bool> {
        match command {
            Command::Hooks { .. }
            | Command::Preview { .. }
            | Command::Bytes { .. }
            | Command::Size { .. }
            | Command::Changes
            | Command::Export { .. }
            | Command::Analyze { .. }
            | Command::Misra { .. }
            | Command::BuildPlan { .. }
            | Command::CubeMx { .. }
            | Command::Drivers { .. }
            | Command::AllowLongPaths
            | Command::FindTarget
            | Command::Import { .. }
            | Command::Starters { .. }
            | Command::New { .. }
            | Command::Init { .. }
            | Command::NewBoard { .. }
            | Command::Sdk { .. }
            | Command::Archives { .. }
            | Command::Lock { .. }
            | Command::Needs { .. }
            | Command::Packages { .. }
            | Command::Update { .. }
            | Command::Doctor
            | Command::Install { .. }
            | Command::Guide { .. }
            | Command::Skill { .. }
            | Command::AddToPath
            | Command::Mcp { .. } => {
                unreachable!("work without the engine")
            }
            Command::Identify => {
                let origin = self.call(IdentifyProgram {})?;
                self.show(&origin, output::origin);
            }
            Command::Actions => {
                let actions = self.call(ListActions {})?;
                self.show(&actions, |actions| output::actions(actions));
            }
            Command::Probes => {
                let probes = self.call(ListProbes {})?;
                self.show(&probes, |probes| {
                    let lines = probes.iter().map(|p| format!("{:<30} {}", p.id, p.name));
                    lines.collect::<Vec<_>>().join("\n")
                });
            }
            Command::Config {
                words,
                command: None,
            } => {
                let search = words.join(" ");
                let mut config = self.call(ReadConfig {
                    changes: Vec::new(),
                    search: search.clone(),
                })?;
                config.entries.retain(|entry| match search.is_empty() {
                    true => entry.own,
                    false => entry.matches(&search),
                });
                self.show(&config, output::config);
            }
            Command::Config {
                command: Some(ConfigCommand::Set { changes, only_try }),
                ..
            } => {
                let tried = self.call(ReadConfig {
                    changes: changes.clone(),
                    search: String::new(),
                })?;
                if !only_try {
                    self.call(SaveConfig { changes })?;
                }
                let result = serde_json::json!({
                    "file": tried.file, "saved": !only_try,
                    "effects": tried.effects, "problems": tried.problems,
                });
                self.show(&result, |_| output::config_change(&tried, !only_try));
            }
            Command::Devices {
                words,
                command: None,
            } => {
                let words = words.join(" ");
                let mut tree = self.call(ReadDevices {
                    additions: Vec::new(),
                    changes: Vec::new(),
                })?;
                tree.devices.retain(|device| match words.is_empty() {
                    true => device.on,
                    false => device.matches(&words),
                });
                self.show(&tree, |tree| output::devices(tree, !words.is_empty()));
            }
            Command::Devices {
                command: Some(DevicesCommand::Find { words }),
                ..
            } => {
                let search = words.join(" ");
                let parts = self.call(FindParts { search })?;
                self.show(&parts, |parts| output::parts(parts));
            }
            Command::Devices {
                command: Some(DevicesCommand::Set { changes, only_try }),
                ..
            } => self.change_devices(Vec::new(), changes, only_try)?,
            Command::Devices {
                command:
                    Some(DevicesCommand::Add {
                        part,
                        on,
                        at,
                        select,
                        name,
                        properties,
                        only_try,
                    }),
                ..
            } => {
                let new = api::NewDevice {
                    compatible: part,
                    bus: on,
                    address: at,
                    select,
                    name,
                    properties,
                };
                self.change_devices(vec![new], Vec::new(), only_try)?
            }
            Command::Partitions { command } => {
                let shows = command.is_none();
                let (changes, only_try) = command.map_or((Vec::new(), true), |c| c.changes());
                let tried = self.call(ReadPartitions {
                    changes: changes.clone(),
                })?;
                if !only_try {
                    self.call(SavePartitions { changes })?;
                }
                self.show(&tried, |tried| {
                    output::partitions(tried, (!shows).then_some(!only_try))
                });
            }
            Command::Images { command: None } => {
                let images = self.call(api::ListImages {})?;
                self.show(&images, |images| output::images(images));
            }
            Command::Images {
                command: Some(ImagesCommand::NewKey),
            } => {
                let key = self.call(api::CreateSigningKey {})?;
                self.show(&serde_json::json!({ "key": key }), |_| {
                    output::new_key(&key)
                });
            }
            Command::Images {
                command: Some(ImagesCommand::Prepare { bluetooth }),
            } => {
                let files = self.call(api::TakeUpdates { bluetooth })?;
                self.show(&files, |files| output::takes_updates(files, bluetooth));
            }
            Command::Images {
                command: Some(ImagesCommand::Nearby),
            } => {
                let devices = self.call(api::ListBluetooth {})?;
                self.show(&devices, |devices| output::nearby(devices));
            }
            Command::Images {
                command: Some(ImagesCommand::Device { port, keep }),
            } => {
                let images = self.call(api::ListDeviceImages {
                    port: port.name(),
                    baud: port.baud,
                    keep,
                })?;
                self.show(&images, |images| output::device_images(images));
            }
            Command::Images {
                command:
                    Some(ImagesCommand::Send {
                        port,
                        file,
                        on_trial,
                    }),
            } => {
                // The engine works in the folder of the project.
                let file = file.map(std::path::absolute).transpose();
                let file = file.map_err(|error| error.to_string())?;
                let update = self.long_call(api::UpdateDevice {
                    port: port.name(),
                    baud: port.baud,
                    file: file.unwrap_or_default().display().to_string(),
                    on_trial,
                })?;
                self.show(&update, output::device_update);
            }
            Command::Tests { command: None } => {
                let tests = self.call(api::ListTests {})?;
                self.show(&tests, output::tests);
            }
            Command::Tests {
                command: Some(TestsCommand::New),
            } => {
                let source = self.call(api::CreateTest {})?;
                self.show(&serde_json::json!({ "source": source }), |_| {
                    format!("Made {source}. Run it with `blinkwright tests run`.")
                });
            }
            Command::Tests {
                command:
                    Some(TestsCommand::Run {
                        board,
                        device,
                        port,
                        tests,
                    }),
            } => {
                let report = self.long_call(api::RunTests {
                    tests,
                    board: board.unwrap_or_default(),
                    device,
                    port: port.unwrap_or_default(),
                })?;
                self.show(&report, output::test_report);
                return Ok(report.success);
            }
            Command::Loaders => {
                let loaders = self.call(ListFlashLoaders {})?;
                self.show(&loaders, |loaders| output::loaders(loaders));
            }
            Command::Chips { text, sources } => {
                self.chips(text.unwrap_or_default().to_uppercase(), sources)?
            }
            Command::Profiles {
                action,
                select,
                program,
            } => {
                let select = match action {
                    Some(ProfilesAction::Add { name, board, kind }) => {
                        let kind = match kind {
                            ProfileKind::Same => api::ProfileKind::Same,
                            ProfileKind::Release => api::ProfileKind::Release,
                            ProfileKind::Debug => api::ProfileKind::Debug,
                        };
                        let new = name.clone();
                        self.call(AddBuildProfile { name, board, kind })?;
                        let mut all = self.call(ListBuildProfiles {})?.into_iter();
                        let added = all.find(|one| one.name == new.trim());
                        self.show(&added, |_| {
                            format!(
                                "Added {new}. Choose it with `blinkwright profiles use {new}`, \
                                 then build."
                            )
                        });
                        return Ok(true);
                    }
                    Some(ProfilesAction::Remove { name }) => {
                        let left = self.call(RemoveBuildProfile { name: name.clone() })?;
                        self.show(&left, |left| match left.is_empty() {
                            true => format!("Removed {name}."),
                            false => format!(
                                "Removed {name}. You changed {}, so it is still there.",
                                left.join(" and ")
                            ),
                        });
                        return Ok(true);
                    }
                    Some(ProfilesAction::Use { name }) => Some(name),
                    None => select,
                };
                if let Some(name) = select {
                    let suggested = |profiles: Vec<api::BuildProfile>| {
                        let mut profiles = profiles.into_iter();
                        profiles.find(|one| one.name == name)?.suggested_program
                    };
                    let is_zephyr = project::system(&self.folder) == project::System::Zephyr;
                    let program = match program {
                        Some(program) => program,
                        // Its folder tells it.
                        None if is_zephyr => String::new(),
                        None => suggested(self.call(ListBuildProfiles {})?).ok_or(
                            "Say what this profile builds, such as --program build/release/firmware.elf",
                        )?,
                    };
                    self.call(SelectBuildProfile {
                        name: name.clone(),
                        program: program.clone(),
                    })?;
                    self.show(
                        &serde_json::json!({"profile": name, "program": program}),
                        |_| match is_zephyr {
                            true => format!("From now on, {name} is built and written."),
                            false => {
                                format!("Selected {name}. Build this profile before programming.")
                            }
                        },
                    );
                } else {
                    let profiles = self.call(ListBuildProfiles {})?;
                    self.show(&profiles, |profiles| output::profiles(profiles));
                }
            }
            Command::CheckZephyr => {
                let problems = self.call(api::CheckZephyr {})?;
                if self.json {
                    print_json(&problems);
                } else if problems.is_empty() {
                    print_line("prj.conf and the overlays are right.");
                }
                for one in problems.iter().filter(|_| !self.json) {
                    let (file, kind) = (
                        one.file.display(),
                        if one.error { "error" } else { "warning" },
                    );
                    print_line(&format!(
                        "{file}:{}:{}: {kind}: {}",
                        one.line, one.column, one.message
                    ));
                }
                return Ok(problems.iter().all(|one| !one.error));
            }
            Command::Boards { text } => {
                let text = text.unwrap_or_default().to_lowercase();
                let mut boards = self.call(ListBoards {})?;
                boards.retain(|board| {
                    let name = format!("{} {}", board.id, board.name);
                    name.to_lowercase().contains(&text)
                });
                self.show(&boards, |boards| {
                    let lines = boards.iter().map(|b| format!("{:<40} {}", b.id, b.name));
                    lines.collect::<Vec<_>>().join("\n")
                });
            }
            Command::Ports => {
                let ports = self.call(ListPorts {})?;
                self.show(&ports, |ports| {
                    let lines = ports.iter().map(|p| format!("{:<40} {}", p.id, p.name));
                    lines.collect::<Vec<_>>().join("\n")
                });
            }
            Command::Build => return self.build(),
            Command::CancelBuild => {
                self.call(CancelBuild { own_only: false })?;
                self.show(&true, |_| "Cancellation requested".into());
            }
            Command::Flash { no_build } => {
                if !no_build && !self.build()? {
                    return Ok(false);
                }
                self.long_call(WriteProgram {})?;
                self.show(&serde_json::json!({ "written": true }), |_| {
                    "Written and started".into()
                });
            }
            Command::Erase { confirm: None } => {
                let chip = Project::load(&self.folder)
                    .unwrap_or_default()
                    .chip(&self.folder);
                if !project::can_erase(&chip) {
                    return Err(
                        "Erasing a whole chip works only with an STM32, a Nordic chip or an ESP32 so far"
                            .into(),
                    );
                }
                let plan = serde_json::json!({ "erased": false, "confirm": chip });
                self.show(&plan, |_| output::erase_plan(&chip));
            }
            Command::Erase {
                confirm: Some(confirm),
            } => {
                self.long_call(EraseChip { confirm })?;
                self.show(&serde_json::json!({ "erased": true }), |_| {
                    "The flash is empty".into()
                });
            }
            Command::Debug { no_build } => {
                if !no_build && !self.build()? {
                    return Ok(false);
                }
                self.forget_events();
                let status = self.call(Connect { program: true })?;
                let project = Project::load(&self.folder).unwrap_or_default();
                if !project.debug.stop_at.is_empty() && status.state == State::Running {
                    self.wait_for_stop(Some(STEP_TIME))?;
                }
                self.status()?;
            }
            Command::TestBoard {
                no_build,
                record,
                setup,
                board,
            } => {
                if !no_build && !self.build()? {
                    return Ok(false);
                }
                let target = record.map(|file| board_test::Target {
                    file,
                    setup: setup.unwrap_or_default(),
                    board: board.unwrap_or_default(),
                });
                return self.test_board(target);
            }
            Command::Attach => {
                // Shows what the engine says about this connection.
                self.long_call(Connect { program: false })?;
                self.status()?;
            }
            Command::Detach => self.call(Disconnect {})?,
            Command::Status => self.status()?,
            Command::State { action } => self.saved_state(action)?,
            Command::Run { wait, seconds } => {
                let limit = seconds.map(seconds_of).transpose()?;
                self.forget_events();
                let state = self.call(Run {})?;
                let state = if wait {
                    self.wait_for_stop(limit)?
                } else {
                    state
                };
                self.show(&state, output::state);
            }
            Command::Halt => {
                let state = self.call(Pause {})?;
                self.show(&state, output::state);
            }
            Command::Step { kind } => {
                self.forget_events();
                self.call(Step { kind: kind.into() })?;
                let state = self.wait_for_stop(Some(STEP_TIME))?;
                self.show(&state, output::state);
            }
            Command::RunTo { place, seconds } => {
                let limit = seconds.map(seconds_of).transpose()?;
                let (file, line) = parse_place(&place, &self.folder)?;
                self.forget_events();
                self.call(RunTo { file, line })?;
                let state = self.wait_for_stop(limit)?;
                self.show(&state, output::state);
            }
            Command::Reset { halt, exact } => {
                let state = self.call(Reset { halt, exact })?;
                self.show(&state, output::state);
            }
            Command::Break(command) => self.breakpoints(command)?,
            Command::Radio { on } => {
                let files = self.call(api::KeepRadio { on })?;
                self.show(&files, |files| output::keeps_radio(files, on));
            }
            Command::Timing { seconds } => {
                if !(0.0..=3600.0).contains(&seconds) {
                    return Err("`--seconds` must be between 0 and 3600".into());
                }
                self.call(StartTiming {})?;
                self.call(Run {})?;
                std::thread::sleep(Duration::from_secs_f64(seconds));
                self.call(StopTiming {})?;
                let timing = self.call(GetTiming {})?;
                self.show(&timing, output::timing);
            }
            Command::Accesses {
                expressions,
                on,
                seconds,
                most,
            } => {
                if !(0.0..=3600.0).contains(&seconds) {
                    return Err("`--seconds` must be between 0 and 3600".into());
                }
                self.call(StartAccesses {
                    expressions,
                    access: on.into(),
                })?;
                self.call(Run {})?;
                std::thread::sleep(Duration::from_secs_f64(seconds));
                self.call(StopTiming {})?;
                let log = self.call(GetAccesses { most })?;
                self.show(&log, output::accesses);
            }
            Command::Timeline {
                expressions,
                seconds,
                most,
            } => {
                if !(0.0..=3600.0).contains(&seconds) {
                    return Err("`--seconds` must be between 0 and 3600".into());
                }
                self.call(StartTimeline { expressions })?;
                self.call(Run {})?;
                std::thread::sleep(Duration::from_secs_f64(seconds));
                self.call(StopTiming {})?;
                let timeline = self.call(GetTimeline {
                    end: None,
                    // All of it, also what ran before the program went on.
                    seconds: f64::from(u32::MAX),
                    parts: 0,
                })?;
                self.show(&timeline, |timeline| output::timeline(timeline, most));
            }
            Command::Threads { select } => self.threads(select)?,
            Command::Cores { select } => {
                if let Some(index) = select {
                    self.call(SelectCore { index })?;
                }
                self.show(&self.call(GetCores {})?, output::cores);
            }
            Command::Objects => {
                let objects = self.call(GetObjects {})?;
                self.show(&objects, output::objects);
            }
            Command::Heap => {
                let heaps = self.call(GetHeap {})?;
                self.show(&heaps, output::heaps);
            }
            Command::Options { command: None } => {
                let options = self.call(GetOptionBytes {})?;
                self.show(&options, output::option_bytes);
            }
            Command::Options {
                command:
                    Some(OptionsCommand::Set {
                        changes,
                        confirm: None,
                        ..
                    }),
            } => {
                let plan = self.call(PlanOptionBytes { changes })?;
                self.show(&plan, output::option_plan);
            }
            Command::Options {
                command:
                    Some(OptionsCommand::Set {
                        changes,
                        confirm: Some(confirm),
                        erase,
                    }),
            } => {
                let options = self.call(SetOptionBytes {
                    changes,
                    confirm,
                    erase,
                })?;
                self.show(&options, output::option_bytes);
            }
            Command::Stack { usage: true, .. } => {
                let stack = self.call(GetStackUse { quick: false })?;
                self.show(&stack, output::stack_use);
            }
            Command::Stack { measure: true, .. } => {
                let stack = self.call(MeasureStack {})?;
                self.show(&stack, output::stack_use);
            }
            Command::Assembly { place } => {
                let assembly = self.call(GetAssembly { place })?;
                self.show(&assembly, output::assembly);
            }
            Command::Stack { .. } => {
                let frames = self.call(GetStack {})?;
                self.show(&frames, |frames| output::stack(frames));
            }
            Command::Locals { frame, format } => {
                let format = format.into();
                let locals = self.call(GetLocals { frame, format })?;
                self.show(&locals, |locals| {
                    let lines = locals.iter().map(|l| output::variable(&l.name, &l.value));
                    lines.collect::<Vec<_>>().join("\n")
                });
            }
            Command::Get {
                expressions,
                frame,
                format,
            } => self.get(expressions, frame, format.into())?,
            Command::Set { expression, value } => {
                let request = Assign {
                    expression: expression.clone(),
                    value,
                    frame: 0,
                };
                let value = self.call(request)?;
                self.show(&value, |value| output::variable(&expression, value));
            }
            Command::Watch {
                expressions,
                rate,
                seconds,
            } => self.watch(expressions, rate, seconds)?,
            Command::Registers => {
                let registers = self.call(GetRegisters {})?;
                self.show(&registers, |registers| {
                    let lines = registers
                        .iter()
                        .map(|r| format!("{:<9} {:#010x}", r.name, r.value));
                    lines.collect::<Vec<_>>().join("\n")
                });
            }
            Command::Memory(command) => return self.memory(command),
            Command::Peripheral(command) => self.peripheral(command)?,
            Command::Serial {
                port,
                baud,
                format,
                reset,
                seconds,
                close: false,
            } => self.serial(port, baud, format, reset, seconds)?,
            Command::Serial { .. } => {
                self.call(CloseSerial {})?;
                self.show(&self.call(GetSerial {})?, |_| "Closed".into());
            }
            Command::Log { send, seconds } => self.log(send, seconds)?,
        }
        Ok(true)
    }

    fn saved_state(&self, action: StateAction) -> Result<()> {
        // The engine has a working folder of its own.
        let absolute = |file| std::path::absolute(file).map_err(|error| error.to_string());
        match action {
            StateAction::Save { file } => {
                let file = absolute(file)?;
                self.call(SaveState { file: file.clone() })?;
                self.show(&file, |file| format!("Saved to {}", file.display()));
            }
            StateAction::Open { file } => {
                let file = absolute(file)?;
                let status = self.call(OpenState { file })?;
                self.show(&status, output::status);
            }
        }
        Ok(())
    }

    fn status(&self) -> Result<()> {
        let status = self.call(GetStatus {})?;
        self.show(&status, output::status);
        Ok(())
    }

    fn change_devices(
        &self,
        additions: Vec<api::NewDevice>,
        changes: Vec<api::DeviceChange>,
        only_try: bool,
    ) -> Result<()> {
        let tried = self.call(ReadDevices {
            additions: additions.clone(),
            changes: changes.clone(),
        })?;
        if !only_try {
            self.call(SaveDevices { additions, changes })?;
        }
        let result = serde_json::json!({
            "file": tried.file, "saved": !only_try, "warnings": tried.warnings,
            "problems": tried.problems, "options": tried.options,
        });
        self.show(&result, |_| output::devices_change(&tried, !only_try));
        Ok(())
    }

    fn chips(&self, text: String, sources: bool) -> Result<()> {
        let mut chips = self.call(ListChips {})?;
        chips.retain(|chip| {
            if sources {
                chip.matches_catalog(&text)
            } else {
                chip.name.to_uppercase().contains(&text)
            }
        });
        if sources && self.json {
            print_json(&chips);
            return Ok(());
        }
        let chips: Vec<_> = chips
            .into_iter()
            .map(|chip| {
                if sources {
                    format!("{} · {}", chip.name, chip.description(&text))
                } else {
                    chip.name
                }
            })
            .collect();
        self.show(&chips, |chips| {
            let mut lines = chips.clone();
            lines.truncate(MOST_CHIPS);
            if chips.len() > MOST_CHIPS {
                lines.push(format!("and {} more", chips.len() - MOST_CHIPS));
            }
            lines.join("\n")
        });
        Ok(())
    }

    fn build(&self) -> Result<bool> {
        let report = self.long_call(RunBuild {})?;
        self.show(&report, |report| {
            let result = if report.cancelled {
                "Cancelled"
            } else if report.success {
                "Built"
            } else {
                "Failed"
            };
            format!("{result} in {:.1} s", report.seconds)
        });
        Ok(report.success)
    }

    /// Shows the output of other tools while it waits for the reply.
    fn long_call<R: Request>(&self, request: R) -> Result<R::Reply>
    where
        R::Reply: Send + 'static,
    {
        let drain = |limit| {
            for event in self.events.try_iter().take(limit) {
                match event.take() {
                    Event::Output(output) => eprint!("{}", output.text),
                    Event::Dropped(count) => {
                        eprintln!("Skipped {count} events. Reduce the data rate.")
                    }
                    _ => {}
                }
            }
        };
        let reply = self.client.call_until(&request, || {
            drain(512);
            false
        });
        drain(usize::MAX);
        reply.map_err(|failure| failure.message)
    }

    fn serial(
        &self,
        port: Option<String>,
        baud: Option<u32>,
        format: Option<String>,
        reset: bool,
        seconds: Option<f64>,
    ) -> Result<()> {
        let end = seconds.map(|s| Instant::now() + Duration::from_secs_f64(s.max(0.0)));
        let open = self.call(GetSerial {})?;
        // The window may have it open already.
        let join = open.port.is_some() && port.is_none() && baud.is_none() && format.is_none();
        if !join {
            let port = port.unwrap_or_default();
            self.call(OpenSerial {
                port,
                baud,
                format,
                reset,
            })?;
        } else if reset {
            self.call(ResetSerial {})?;
        }
        let result = std::thread::scope(|_| {
            let (sender, lines) = std::sync::mpsc::sync_channel(8);
            std::thread::spawn(move || serial_input(std::io::stdin().lock(), sender));
            loop {
                for line in lines.try_iter().take(8) {
                    self.call(SendSerial { text: line? })?;
                }
                let soon = Instant::now() + Duration::from_millis(50);
                match self.event(Some(end.map_or(soon, |end| end.min(soon))))? {
                    Some(Event::Received(output)) if self.json => print_json(&output),
                    Some(Event::Received(output)) => {
                        let mut out = std::io::stdout();
                        let written = out.write_all(output.text.as_bytes());
                        if written.and_then(|()| out.flush()).is_err() {
                            break;
                        }
                    }
                    Some(Event::Serial(state)) if !state.problem.is_empty() => {
                        return Err(state.problem);
                    }
                    // Also an update of the device borrows it for a while.
                    Some(Event::Serial(state)) if state.port.is_none() => {
                        eprintln!(
                            "The serial port was closed. Its text goes on when somebody opens it again."
                        );
                    }
                    _ => {}
                }
                if end.is_some_and(|end| Instant::now() >= end) {
                    break;
                }
            }
            Ok(())
        });
        if !join {
            let closed = self.call(CloseSerial {});
            result?;
            closed?;
        } else {
            result?;
        }
        Ok(())
    }

    /// Whether the engine has written this since the last events were taken.
    fn told(&self, text: &str) -> bool {
        let mut events = self.events.try_iter().map(client::events::Pending::take);
        events.any(|event| matches!(event, Event::Output(output) if output.text.contains(text)))
    }

    /// Older events must not look like the result of the next command.
    fn forget_events(&self) {
        for pending in self.events.try_iter() {
            drop(pending.take());
        }
    }

    fn event(&self, end: Option<Instant>) -> Result<Option<Event>> {
        let event = match end {
            Some(end) => {
                let left = end.saturating_duration_since(Instant::now());
                match self.events.recv_timeout(left) {
                    Err(RecvTimeoutError::Timeout) => return Ok(None),
                    event => event.ok(),
                }
            }
            None => self.events.recv().ok(),
        };
        match event.map(client::events::Pending::take) {
            Some(Event::Dropped(count)) => {
                eprintln!("Skipped {count} events. Reduce the data rate.");
                Ok(Some(Event::Dropped(count)))
            }
            Some(Event::Closed) | None => Err("the engine has ended".into()),
            Some(Event::Lost(why)) => Err(why),
            event => Ok(event),
        }
    }

    fn wait_for_stop(&self, limit: Option<Duration>) -> Result<State> {
        let end = limit.map(|limit| Instant::now() + limit);
        loop {
            match self.event(end)? {
                Some(Event::State(state @ State::Halted(_))) => return Ok(state),
                Some(Event::State(State::Disconnected)) => {
                    return Err(ENDED.into());
                }
                Some(_) => {}
                None => {
                    return Err("the program did not stop in this time, and still runs".into());
                }
            }
        }
    }

    fn breakpoints(&self, command: Break) -> Result<()> {
        let mut files: BTreeMap<PathBuf, Vec<LineBreakpoint>> = BTreeMap::new();
        for Breakpoint {
            file, line, rule, ..
        } in self.call(ListBreakpoints {})?
        {
            let lines = files.entry(file).or_default();
            lines.push(LineBreakpoint { line, rule });
        }
        let data = self.call(ListWatchpoints {})?;
        let mut data: Vec<_> = data.into_iter().map(|data| data.watchpoint).collect();
        let before = data.clone();
        let mut changed = Vec::new();
        let mut added = Vec::new();
        match command {
            Break::List => {}
            Break::Clear => {
                changed.extend(files.keys().cloned());
                files.clear();
                data.clear();
            }
            Break::Add { places, rule } => {
                let rule = Rule::from(rule);
                for place in places {
                    let (file, line) = parse_place(&place, &self.folder)?;
                    let rule = rule.clone();
                    let lines = files.entry(file.clone()).or_default();
                    lines.retain(|known| known.line != line);
                    lines.push(LineBreakpoint { line, rule });
                    added.push((file.clone(), line, place));
                    changed.push(file);
                }
            }
            Break::Data {
                expression,
                on,
                rule,
            } => {
                data.retain(|known| known.expression != expression);
                data.push(Watchpoint {
                    expression,
                    access: on.into(),
                    rule: rule.into(),
                });
            }
            Break::Remove { places } => {
                for place in places {
                    let count = data.len();
                    data.retain(|known| known.expression != place);
                    if data.len() < count {
                        continue;
                    }
                    let unknown = || format!("there is no breakpoint at {place}");
                    let (file, line) = parse_place(&place, &self.folder).map_err(|_| unknown())?;
                    let lines = files.entry(file.clone()).or_default();
                    let count = lines.len();
                    lines.retain(|known| known.line != line);
                    if lines.len() == count {
                        return Err(unknown());
                    }
                    changed.push(file);
                }
            }
        }
        for file in changed {
            let lines = files.get(&file).cloned().unwrap_or_default();
            self.call(SetBreakpoints { file, lines })?;
        }
        if data != before {
            self.call(SetWatchpoints { watchpoints: data })?;
        }
        let breakpoints = self.call(ListBreakpoints {})?;
        let watchpoints = self.call(ListWatchpoints {})?;
        let slots = self.call(GetSlots {})?;
        // A script that waits for this stop would wait forever.
        let why_lost = |file: &Path, line: u32, place: &str| {
            let mut all = breakpoints.iter();
            let one = all.find(|one| one.file == file && one.line == line)?;
            match &one.state {
                BreakpointState::NoCode => Some(format!(
                    "no code at {place}, so the program would never stop there. Choose a line with \
                     a statement."
                )),
                BreakpointState::Wrong { why } => {
                    Some(format!("the breakpoint at {place} was not set: {why}."))
                }
                _ => None,
            }
        };
        let lost: Vec<_> = added
            .iter()
            .filter_map(|(file, line, place)| Some((file, line, why_lost(file, *line, place)?)))
            .collect();
        if !lost.is_empty() {
            for &(file, ..) in &lost {
                let mut lines = files.get(file).cloned().unwrap_or_default();
                let is_lost = |line| lost.iter().any(|&(f, l, _)| f == file && *l == line);
                lines.retain(|one| !is_lost(one.line));
                self.call(SetBreakpoints {
                    file: file.clone(),
                    lines,
                })?;
            }
            let reasons: Vec<_> = lost.iter().map(|(_, _, why)| why.as_str()).collect();
            let others = match lost.len() == added.len() {
                true => "",
                false => " The other breakpoints are set.",
            };
            return Err(format!("{}{others}", reasons.join(" ")));
        }
        if self.json {
            print_json(
                &serde_json::json!({ "lines": breakpoints, "data": watchpoints, "slots": slots }),
            );
            return Ok(());
        }
        for breakpoint in &breakpoints {
            print_line(&output::breakpoint(breakpoint));
        }
        for watchpoint in &watchpoints {
            print_line(&output::watchpoint(watchpoint));
        }
        if let Some(slots) = slots {
            print_line(&output::slots(slots));
        }
        Ok(())
    }

    fn get(&self, expressions: Vec<String>, frame: usize, format: Format) -> Result<()> {
        let mut values = Vec::new();
        for expression in expressions {
            let request = Evaluate {
                expression: expression.clone(),
                frame,
                format,
            };
            let value = self.call(request)?;
            values.push(Named {
                name: expression,
                value,
            });
        }
        self.show(&values, |values| {
            let mut lines = Vec::new();
            for named in values {
                lines.push(output::variable(&named.name, &named.value));
            }
            lines.join("\n")
        });
        Ok(())
    }

    fn watch(&self, expressions: Vec<String>, rate: u32, seconds: Option<f64>) -> Result<()> {
        // A wrong name is an error here, not an empty column. A program that is in
        // Stop now can wake up later.
        for expression in &expressions {
            let value = self.client.call(&Evaluate {
                expression: expression.clone(),
                frame: 0,
                format: Format::Automatic,
            });
            if let Err(failure) = value
                && failure.code != Failure::ASLEEP
            {
                return Err(failure.message);
            }
        }
        if !self.json {
            let names = expressions.iter().map(|name| csv(name));
            print_line(&format!("time,{}", names.collect::<Vec<_>>().join(",")));
        }
        self.call(SetWatch {
            expressions,
            rate,
            format: Format::Automatic,
        })?;
        let end = end_after(seconds)?;
        while let Some(event) = self.event(end)? {
            match event {
                Event::Samples(samples) => {
                    for point in samples.points {
                        self.print_sample(&point);
                    }
                }
                Event::State(State::Disconnected) => return Err(ENDED.into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// With `--json`, each line is one sample, so that a reader needs no end.
    fn print_sample(&self, sample: &Sample) {
        if self.json {
            let line = serde_json::to_string(sample).expect("samples are valid JSON");
            return print_line(&line);
        }
        let values = sample.values.iter();
        let values = values.map(|value| value.map_or(String::new(), |v| v.to_string()));
        let values: Vec<_> = values.collect();
        print_line(&format!("{:.4},{}", sample.time, values.join(",")));
    }

    /// Returns false if a comparison found differences.
    fn memory(&self, command: MemoryCommand) -> Result<bool> {
        let bytes = |text: &str| {
            hex::decode(text.trim_start_matches("0x"))
                .filter(|bytes| !bytes.is_empty())
                .ok_or("the data must be hexadecimal bytes, for example 01A0")
        };
        match command {
            MemoryCommand::Read {
                address,
                length,
                output: Some(file),
            } => {
                // The engine has another working folder.
                let file = std::path::absolute(file).map_err(|error| error.to_string())?;
                if takes_a_stream(&file) {
                    self.copy_memory(address, length, &file)?;
                    return Ok(true);
                }
                self.call(SaveMemory {
                    address,
                    length,
                    file,
                })?;
            }
            MemoryCommand::Read {
                address, length, ..
            } => {
                let memory = self.call(ReadMemory { address, length })?;
                self.show(&memory, output::memory);
            }
            MemoryCommand::Variables {
                address,
                length,
                format,
            } => {
                let format = format.into();
                let cells = self.call(DescribeMemory {
                    address,
                    length,
                    format,
                })?;
                self.show(&cells, |cells| output::cells(cells));
            }
            MemoryCommand::Write { address, data } => {
                let data = bytes(&data)?;
                self.call(WriteMemory { address, data })?;
            }
            MemoryCommand::Find {
                address,
                length,
                data,
            } => {
                let data = bytes(&data)?;
                let found = self.call(FindMemory {
                    first_only: false,
                    address,
                    length,
                    data,
                })?;
                self.show(&found.found, |found| {
                    let lines = found.iter().map(|address| format!("{address:#010x}"));
                    lines.collect::<Vec<_>>().join("\n")
                });
                if let Some(end) = found.end {
                    eprintln!("The memory ends at {end:#010x}, and with it the search.");
                }
                return Ok(!found.found.is_empty());
            }
            MemoryCommand::Fill {
                address,
                length,
                data,
            } => {
                let data = bytes(&data)?;
                self.call(FillMemory {
                    address,
                    length,
                    data,
                })?;
            }
            MemoryCommand::Compare { address, file } => {
                let file = file.map(std::path::absolute).transpose();
                let file = file.map_err(|error| error.to_string())?;
                let address = address.unwrap_or_default();
                let result = self.call(CompareMemory { address, file })?;
                self.show(&result, output::comparison);
                return Ok(result.differences.is_empty());
            }
        }
        Ok(true)
    }

    /// A pipe or a device takes the bytes as they come.
    fn copy_memory(&self, address: String, length: u32, file: &Path) -> Result<()> {
        const PART: u32 = 64 * 1024;
        let failure = |why| format!("{}: {}", file.display(), storage::explain(&why));
        // Behind what a redirection with `>>` has written before.
        let output = std::fs::OpenOptions::new().append(true).open(file);
        let mut output = output.map_err(failure)?;
        let (mut address, mut left) = (address, length);
        while left > 0 {
            let length = left.min(PART);
            let memory = self.call(ReadMemory { address, length })?;
            match output.write_all(&memory.data) {
                // The reader, for example `head`, has enough.
                Err(why) if why.kind() == std::io::ErrorKind::BrokenPipe => return Ok(()),
                result => result.map_err(failure)?,
            }
            address = format!("{:#x}", memory.address.wrapping_add(length));
            left -= length;
        }
        Ok(())
    }

    fn peripheral(&self, command: PeripheralCommand) -> Result<()> {
        match command {
            PeripheralCommand::List => {
                let list = self.call(ListPeripherals {})?;
                self.show(&list, |list| {
                    let mut lines = Vec::new();
                    for entry in list {
                        let (name, address) = (&entry.name, entry.address);
                        lines.push(format!("{name:<16} {address:#010x}  {}", entry.description));
                    }
                    lines.join("\n")
                });
            }
            PeripheralCommand::Read { path } => {
                let values = self.call(ReadPeripheral { path: path.clone() })?;
                if self.json {
                    print_json(&values);
                    return Ok(());
                }
                let (name, one) = path.split_once('.').unwrap_or((&path, ""));
                let name = name.to_owned();
                let registers = self.call(DescribePeripheral { name })?;
                for value in &values {
                    let register = registers.iter().find(|r| r.name == value.name);
                    let Some(register) = register else {
                        continue;
                    };
                    print_line(&output::register(register, value.value));
                    if let (false, Some(value)) = (one.is_empty(), value.value) {
                        for field in &register.fields {
                            print_line(&output::field(field, field.value(value)));
                        }
                    }
                }
            }
            PeripheralCommand::Find { text } => {
                let found = self.call(FindRegisters { text: text.clone() })?;
                if found.is_empty() && !self.json {
                    print_line(&format!(
                        "No register has `{text}` in its name or description"
                    ));
                    return Ok(());
                }
                self.show(&found, |found| {
                    let line = |entry: &RegisterEntry| {
                        let (path, address) = (&entry.path, entry.address);
                        format!("{path:<20} {address:#010x}  {}", entry.description)
                    };
                    found.iter().map(line).collect::<Vec<_>>().join("\n")
                });
            }
            PeripheralCommand::Explain { code } => {
                let meaning = self.call(ExplainRegister { code: code.clone() })?;
                let meaning = meaning.ok_or_else(|| {
                    format!(
                        "`{code}` is no register of this chip, or its description is not on this \
                         computer. `blinkwright peripheral list` gets it if it can"
                    )
                })?;
                self.show(&meaning, output::meaning);
            }
            PeripheralCommand::Write { path, value } => {
                self.call(WritePeripheral { path, value })?;
            }
        }
        Ok(())
    }

    fn log(&self, send: Option<String>, seconds: Option<f64>) -> Result<()> {
        if !self.call(GetStatus {})?.state.is_connected() {
            return Err("no chip is connected".into());
        }
        if let Some(text) = send {
            self.call(SendLog {
                text: format!("{text}\n"),
            })?;
        }
        let end = end_after(seconds)?;
        while let Some(event) = self.event(end)? {
            match event {
                Event::Log(log) if self.json => {
                    let line = serde_json::to_string(&log).expect("texts are valid JSON");
                    print_line(&line);
                }
                Event::Log(log) => {
                    let mut out = std::io::stdout();
                    if write!(out, "{}", log.text)
                        .and_then(|()| out.flush())
                        .is_err()
                    {
                        break;
                    }
                }
                Event::Messages(messages) => {
                    for message in messages {
                        if self.json {
                            let line = serde_json::to_string(&message);
                            print_line(&line.expect("texts are valid JSON"));
                        } else {
                            print_line(&format!("{:.4} {}", message.time, message.text));
                        }
                    }
                }
                Event::State(State::Disconnected) => return Err(ENDED.into()),
                _ => {}
            }
        }
        Ok(())
    }
}

fn end_after(seconds: Option<f64>) -> Result<Option<Instant>> {
    let Some(seconds) = seconds else {
        return Ok(None);
    };
    Ok(Instant::now().checked_add(seconds_of(seconds)?))
}

fn seconds_of(seconds: f64) -> Result<Duration> {
    Duration::try_from_secs_f64(seconds).map_err(|_| "the time is not valid".into())
}

/// Expressions can contain commas and quotes.
fn csv(text: &str) -> String {
    if text.contains([',', '"']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.into()
    }
}

/// `src/main.c:42`, seen from the current folder, or else from the project.
fn parse_place(text: &str, project: &Path) -> Result<(PathBuf, u32)> {
    let wrong = || format!("`{text}` is not a place such as src/main.c:42");
    let (file, line) = text.rsplit_once(':').ok_or_else(wrong)?;
    let line = line.parse().ok().filter(|line| *line > 0);
    let line = line.ok_or_else(wrong)?;
    let file = Path::new(file);
    let path = dunce::canonicalize(file).or_else(|_| dunce::canonicalize(project.join(file)));
    let missing = |_| {
        format!(
            "There is no file {} in this folder or in the project {}.",
            file.display(),
            project.display()
        )
    };
    Ok((path.map_err(missing)?, line))
}

#[test]
fn finds_files_of_the_project() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/demo");
    let (file, line) = parse_place("src/startup.c:7", &project).unwrap();
    let wanted = dunce::canonicalize(project.join("src/startup.c")).unwrap();
    assert_eq!((file, line), (wanted, 7));
    // A file of the current folder comes first.
    let (file, _) = parse_place("src/main.rs:1", &project).unwrap();
    assert!(file.ends_with("cli/src/main.rs"), "{}", file.display());
    let error = parse_place("src/nothing.c:7", &project).unwrap_err();
    assert!(error.contains("src/nothing.c"), "{error}");
}

#[test]
fn serial_input_limits_lines_and_normalizes_endings() {
    let (sender, lines) = std::sync::mpsc::sync_channel(4);
    serial_input("a\r\nb\nc".as_bytes(), sender);
    assert_eq!(
        lines.iter().collect::<Result<Vec<_>>>().unwrap(),
        ["a\n", "b\n", "c\n"]
    );
    let (sender, lines) = std::sync::mpsc::sync_channel(1);
    serial_input("x".repeat(65537).as_bytes(), sender);
    assert!(lines.try_recv().unwrap().is_err());
}
