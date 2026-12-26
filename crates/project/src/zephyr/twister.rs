//! The tests of a Zephyr project, which Zephyr's program Twister builds and
//! runs: where they are, a first one, and what came out.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{Project, system::setting};

/// Where Twister writes. Its own choice too.
pub const OUTPUT: &str = "twister-out";
/// Twister takes only the first one of a folder. Zephyr 4.4 and older do not know
/// `tests.yaml`.
const FILES: [&str; 3] = ["testcase.yaml", "tests.yaml", "sample.yaml"];
const FIRST: &str = "tests/first";
const DEEPEST: usize = 6;
const MOST_FILES: usize = 500;
/// Lines of the output that a failure keeps.
const LAST_LINES: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Test {
    /// Such as `app.first`.
    pub name: String,
    /// The folder with its program.
    pub folder: PathBuf,
}

/// All tests below the project, without what builds have left.
pub fn find(folder: &Path) -> Vec<Test> {
    let mut found = Vec::new();
    let mut open = vec![(folder.to_owned(), 0)];
    let mut read = 0;
    while let Some((place, depth)) = open.pop() {
        let mut texts = FILES
            .iter()
            .filter_map(|name| fs::read_to_string(place.join(name)).ok());
        if let Some(text) = texts.next() {
            found.extend(names(&text).into_iter().map(|name| Test {
                name,
                folder: place.clone(),
            }));
            read += 1;
        }
        if depth == DEEPEST || read >= MOST_FILES {
            continue;
        }
        for entry in fs::read_dir(&place).into_iter().flatten().flatten() {
            // A link could lead back to a folder above.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && is_searched(&entry.path()) {
                open.push((entry.path(), depth + 1));
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Not what builds have left, and not other repositories, such as Zephyr itself
/// if the project is a workspace of west.
fn is_searched(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let is_output = name == "build" || name.starts_with("build-") || name.starts_with(OUTPUT);
    !is_output && !name.starts_with('.') && !folder.join(".git").exists()
}

/// The folders for Twister, which looks in all below them too.
pub fn roots(tests: &[Test]) -> Vec<&Path> {
    let mut folders: Vec<_> = tests.iter().map(|test| test.folder.as_path()).collect();
    folders.sort();
    let mut roots: Vec<&Path> = Vec::new();
    for folder in folders {
        if !roots.iter().any(|root| folder.starts_with(root)) {
            roots.push(folder);
        }
    }
    roots
}

/// The names below `tests:`. Comments and the settings of each are deeper.
fn names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut depth = None;
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if indent == 0 {
            inside = trimmed.trim_end() == "tests:";
            continue;
        }
        let is_name = inside && *depth.get_or_insert(indent) == indent;
        if let Some((name, _)) = trimmed.split_once(':').filter(|_| is_name) {
            names.push(name.trim_matches(['"', '\'']).to_owned());
        }
    }
    names
}

/// Where the tests of a project are built and run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// As `west` calls it.
    pub board: String,
    /// Otherwise the tests are only built.
    pub runs: bool,
    /// The board on the desk, not one that this computer emulates.
    pub real: bool,
    /// Why it is not simply the board of the project.
    pub note: String,
}

const COMPUTER: &str = "native_sim";

/// `system` is that of this computer, as in `std::env::consts::OS`. Without a
/// `wanted` board, it is the one of the project if Twister can run it.
pub fn choose_board(
    workspace: &Path,
    folder: &Path,
    project: &Project,
    wanted: &str,
    system: &str,
) -> Result<Place, String> {
    let own = own_board(folder, project);
    let runs = |board: &str| is_run_here(workspace, board, system);
    let place = |board: String, note: String| Place {
        runs: runs(&board),
        real: false,
        board,
        note,
    };
    if !wanted.is_empty() {
        let note = match runs(wanted) {
            true => String::new(),
            false if is_computer(wanted) => return Err(no_computer()),
            false => format!(
                "{wanted} is not emulated, so its tests are only built. If it is connected and \
                 the board of the project, run them on the device."
            ),
        };
        return Ok(place(wanted.to_owned(), note));
    }
    if runs(&own) {
        return Ok(place(own, String::new()));
    }
    let Some(board) = boards_to_run(workspace, folder, project, system)
        .into_iter()
        .next()
    else {
        return Err(
            "This version of Zephyr has no emulated board for Arm chips. Choose another version \
             in Project settings, or name a board to only build the tests for it."
                .into(),
        );
    };
    let why = match own.as_str() {
        "" => "The project names no board".into(),
        own if is_computer(own) => format!("{own} works only on Linux"),
        own => format!("{own} is not emulated"),
    };
    let note = format!("{why}, so the tests run on {board} instead.");
    Ok(place(board, note))
}

fn no_computer() -> String {
    format!("{COMPUTER} works only on Linux. Leave the board out, and an emulated one is used.")
}

fn is_computer(board: &str) -> bool {
    board.split('/').next() == Some(COMPUTER)
}

/// The board on the desk. Only that of the project is known to be connected.
pub fn choose_device(folder: &Path, project: &Project, wanted: &str) -> Result<Place, String> {
    let own = own_board(folder, project);
    if own.is_empty() {
        return Err("The project names no board yet. Choose it in Project settings.".into());
    }
    if is_computer(&own) || own.starts_with("qemu_") {
        return Err(format!(
            "{own}, the board of the project, is an emulated one. Run the tests on this computer."
        ));
    }
    if !wanted.is_empty() && wanted != own {
        return Err(format!(
            "Tests on a device run on the board of the project, {own}. To use {wanted}, choose it \
             in Project settings."
        ));
    }
    Ok(Place {
        board: own,
        runs: true,
        real: true,
        note: String::new(),
    })
}

/// Whether this version of Twister lets another program write the tests.
pub fn can_use_device(workspace: &Path) -> bool {
    let options = "zephyr/scripts/pylib/twister/twisterlib/environment.py";
    let text = fs::read_to_string(workspace.join(options)).unwrap_or_default();
    text.contains("\"--flash-command\"")
}

/// The board of the project, or of its last build.
pub fn own_board(folder: &Path, project: &Project) -> String {
    let project = project.clone().with_profile();
    if !project.target.board.is_empty() {
        return project.target.board;
    }
    let config = super::images::main_config(folder, &project);
    let built = setting(&config, "CONFIG_BOARD_TARGET").filter(|board| !board.is_empty());
    built
        .or_else(|| super::board::only(folder))
        .unwrap_or_default()
}

/// Whether Twister starts programs for this board on this computer. Those for
/// simulators that somebody has to buy or install by hand are left out.
fn is_run_here(workspace: &Path, board: &str, system: &str) -> bool {
    let simulators = simulators(workspace, board);
    match is_computer(board) {
        true => system == "linux" && !simulators.is_empty(),
        false => simulators.iter().any(|one| one == "qemu"),
    }
}

/// What the description of the board for Twister names. Empty if it has none.
fn simulators(workspace: &Path, board: &str) -> Vec<String> {
    let full = without_revision(board);
    // `qemu_cortex_m3/ti_lm3s6965` is described as `qemu_cortex_m3`.
    let short = full.split('/').next().unwrap_or_default();
    let mut open = vec![(workspace.join("zephyr/boards"), 0)];
    let mut found = Vec::new();
    while let Some((place, depth)) = open.pop() {
        for entry in fs::read_dir(&place).into_iter().flatten().flatten() {
            let path = entry.path();
            // Such as `boards/st/nucleo_f446re`.
            if depth < 2 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                open.push((path, depth + 1));
                continue;
            }
            let Some((name, text)) = described(&path) else {
                continue;
            };
            if name == full {
                return named_simulators(&text);
            }
            if name == short {
                found = named_simulators(&text);
            }
        }
    }
    found
}

/// `nrf5340dk@2.0.0/nrf5340/cpuapp` is `nrf5340dk/nrf5340/cpuapp`.
fn without_revision(board: &str) -> String {
    let Some((name, rest)) = board.split_once('@') else {
        return board.to_owned();
    };
    match rest.split_once('/') {
        Some((_, rest)) => format!("{name}/{rest}"),
        None => name.to_owned(),
    }
}

/// Older versions of Zephyr write `simulation: qemu`, newer ones a list.
fn named_simulators(text: &str) -> Vec<String> {
    let mut lines = text.lines();
    let Some(first) = lines.find_map(|line| line.strip_prefix("simulation:")) else {
        return Vec::new();
    };
    if !first.trim().is_empty() {
        return vec![first.trim().to_owned()];
    }
    let inside = lines.take_while(|line| line.starts_with([' ', '-']));
    let names = inside.filter_map(|line| line.trim().strip_prefix("- name:"));
    names.map(|name| name.trim().to_owned()).collect()
}

/// The boards on which this computer can run tests, the one that is most like
/// the chip of the project first.
pub fn boards_to_run(
    workspace: &Path,
    folder: &Path,
    project: &Project,
    system: &str,
) -> Vec<String> {
    let mut boards = emulated_boards(workspace, folder, project);
    if is_run_here(workspace, COMPUTER, system) {
        boards.push(COMPUTER.into());
    }
    let own = own_board(folder, project);
    if !boards.contains(&own) && is_run_here(workspace, &own, system) {
        boards.insert(0, own);
    }
    boards
}

fn emulated_boards(workspace: &Path, folder: &Path, project: &Project) -> Vec<String> {
    let boards = workspace.join("zephyr/boards");
    let places = ["arm/mps2", "qemu/cortex_m0", "qemu/cortex_m3"];
    let files = places
        .iter()
        .flat_map(|place| fs::read_dir(boards.join(place)).ok());
    let files = files.flatten().flatten().map(|file| file.path());
    let there: Vec<_> = files.filter_map(|file| described(&file)).collect();
    let mut wanted = vec![
        "mps2/an386",
        "mps2/an385",
        "mps2/an521/cpu0",
        "qemu_cortex_m3",
        "qemu_cortex_m0",
    ];
    let config = super::images::main_config(folder, project);
    let is_core = |name: &str| setting(&config, &format!("CONFIG_CPU_{name}")).is_some();
    let like = if is_core("CORTEX_M0") || is_core("CORTEX_M0PLUS") {
        "qemu_cortex_m0"
    } else if is_core("CORTEX_M3") {
        "qemu_cortex_m3"
    } else if is_core("CORTEX_M33") || is_core("CORTEX_M55") {
        "mps2/an521/cpu0"
    } else {
        "mps2/an386"
    };
    wanted.sort_by_key(|board| *board != like);
    let known = wanted
        .into_iter()
        .filter(|board| there.iter().any(|(name, _)| name == board));
    known.map(str::to_owned).collect()
}

/// The name in a description of a board for Twister, and all of its text.
fn described(file: &Path) -> Option<(String, String)> {
    if file.extension()? != "yaml" {
        return None;
    }
    let text = fs::read_to_string(file).ok()?;
    let mut lines = text.lines();
    let name = lines.find_map(|line| line.strip_prefix("identifier:"))?;
    let name = name.trim().to_owned();
    Some((name, text))
}

/// Writes a small test that passes, to begin with. Answers with its source.
pub fn create_first(folder: &Path) -> Result<PathBuf, String> {
    let place = folder.join(FIRST);
    if place.symlink_metadata().is_ok() {
        return Err(format!(
            "The folder {FIRST} is already there, and nothing in it is replaced."
        ));
    }
    let files = [
        (
            "CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.20.0)\n\
             find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})\n\
             project(first_test)\n\n\
             # Add the files of your program that you want to test.\n\
             target_sources(app PRIVATE src/main.c)\n",
        ),
        ("prj.conf", "CONFIG_ZTEST=y\n"),
        (
            "testcase.yaml",
            "tests:\n  # The name needs a dot.\n  app.first:\n    timeout: 30\n",
        ),
        (
            "src/main.c",
            "#include <zephyr/ztest.h>\n\n\
             ZTEST_SUITE(first, NULL, NULL, NULL, NULL, NULL);\n\n\
             ZTEST(first, test_adds)\n{\n\tzassert_equal(1 + 1, 2, \"one and one is two\");\n}\n",
        ),
    ];
    let write = || -> io::Result<()> {
        fs::create_dir_all(place.join("src"))?;
        for (name, text) in files {
            storage::create(&place.join(name), text)?;
        }
        Ok(())
    };
    write().map_err(|error| format!("{}: {error}", place.display()))?;
    Ok(place.join("src/main.c"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    /// It could not be built or started.
    Error,
    /// Something before it failed, so it never ran.
    Blocked,
    /// Not meant for this board, or switched off by its author.
    Skipped,
    /// For a board that is not emulated.
    OnlyBuilt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub name: String,
    pub outcome: Outcome,
    pub reason: String,
    /// Where it failed.
    pub place: Option<(PathBuf, u32)>,
    pub seconds: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub name: String,
    pub board: String,
    pub outcome: Outcome,
    pub reason: String,
    /// The first error of the compiler.
    pub place: Option<(PathBuf, u32)>,
    pub build_seconds: f32,
    pub run_seconds: f32,
    pub cases: Vec<Case>,
    /// The end of what the program printed, or of the build. Only if it failed.
    pub log: String,
}

/// Reads `twister.json`. Each of the `tests` that Twister leaves out counts as
/// an error, because nobody would miss it.
pub fn read(text: &str, tests: &[Test]) -> Result<Vec<Run>, String> {
    let report: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let suites = report["testsuites"].as_array();
    let suites = suites.ok_or("Twister wrote no list of tests")?;
    let mut runs: Vec<_> = suites.iter().map(|suite| result(suite, tests)).collect();
    let lost = tests
        .iter()
        .filter(|test| !runs.iter().any(|run| run.name == test.name));
    let lost: Vec<_> = lost.map(|test| left_out(&test.name)).collect();
    runs.extend(lost);
    Ok(runs)
}

fn left_out(name: &str) -> Run {
    Run {
        name: name.to_owned(),
        board: String::new(),
        outcome: Outcome::Error,
        reason: "Twister did not take this test. The output of the run tells why".into(),
        place: None,
        build_seconds: 0.0,
        run_seconds: 0.0,
        cases: Vec::new(),
        log: String::new(),
    }
}

/// How many cases ended in each way. A test without cases counts as one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub passed: u32,
    pub failed: u32,
    pub errors: u32,
    pub blocked: u32,
    pub skipped: u32,
    pub only_built: u32,
}

impl Counts {
    pub fn of(runs: &[Run]) -> Self {
        let mut counts = Self::default();
        for run in runs {
            counts.add(run);
        }
        counts
    }

    fn add(&mut self, run: &Run) {
        let mut all: Vec<_> = run.cases.iter().map(|case| case.outcome).collect();
        let is_told = match run.outcome {
            Outcome::Failed | Outcome::Error => all.contains(&run.outcome),
            _ => !all.is_empty(),
        };
        // A build that fails blocks its cases, and none of them is the error.
        if !is_told {
            all.push(run.outcome);
        }
        for outcome in all {
            *match outcome {
                Outcome::Passed => &mut self.passed,
                Outcome::Failed => &mut self.failed,
                Outcome::Error => &mut self.errors,
                Outcome::Blocked => &mut self.blocked,
                Outcome::Skipped => &mut self.skipped,
                Outcome::OnlyBuilt => &mut self.only_built,
            } += 1;
        }
    }

    /// Only if something ran, and nothing went wrong.
    pub fn is_success(&self) -> bool {
        self.passed > 0 && !self.is_broken()
    }

    pub fn is_broken(&self) -> bool {
        self.failed + self.errors + self.blocked > 0
    }
}

/// Why a run proves nothing, although no test failed.
pub fn why_nothing_ran(runs: &[Run], place: &Place) -> Option<String> {
    let counts = Counts::of(runs);
    if counts.passed > 0 || counts.is_broken() {
        return None;
    }
    if runs.is_empty() {
        return Some("No test ran: Twister found none.".into());
    }
    let (board, reason) = (&place.board, first_reason(runs));
    Some(match counts.only_built > 0 {
        true if place.runs => format!("No test ran, they were only built: {reason}."),
        true => format!(
            "No test ran, they were only built, because {board} is not emulated. Leave the board \
             out to run them on an emulated one."
        ),
        false => format!(
            "No test ran on {board}: {reason}. Look at the filters of the test, such as \
             platform_allow."
        ),
    })
}

fn first_reason(runs: &[Run]) -> &str {
    let cases = runs.iter().flat_map(|run| &run.cases);
    let own = runs.iter().map(|run| &run.reason);
    let mut all = own.chain(cases.map(|case| &case.reason));
    let reason = all.find(|reason| !reason.is_empty());
    reason.map_or("all are skipped", |reason| reason.trim_end_matches('.'))
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

/// Twister writes its times as text.
fn number(value: &Value, name: &str) -> f32 {
    text(value, name).parse().unwrap_or_default()
}

fn outcome(value: &Value) -> Option<Outcome> {
    Some(match value["status"].as_str()? {
        "passed" => Outcome::Passed,
        // What only started never came to its end.
        "failed" | "started" => Outcome::Failed,
        "error" => Outcome::Error,
        "blocked" => Outcome::Blocked,
        "not run" => Outcome::OnlyBuilt,
        "skipped" | "filtered" => Outcome::Skipped,
        _ => return None,
    })
}

fn result(suite: &Value, tests: &[Test]) -> Run {
    // Older versions put the folder before the name.
    let full = text(suite, "name");
    let name = full.rsplit('/').next().unwrap_or(full);
    let outcome = match outcome(suite).unwrap_or(Outcome::Blocked) {
        // Zephyr 3.7 says that a test passed which it only built.
        Outcome::Passed if suite["runnable"] == false => Outcome::OnlyBuilt,
        outcome => outcome,
    };
    let log = text(suite, "log").replace('\r', "");
    let source = tests.iter().find(|test| test.name == name);
    let failures = failures(&log, source.map(|test| test.folder.as_path()));
    let cases = suite["testcases"].as_array().into_iter().flatten();
    let mut cases: Vec<_> = cases
        .map(|value| case(value, name, outcome, &failures))
        .collect();
    if let Some((test, why)) = crash(&log) {
        let is_it = |case: &&mut Case| {
            let short = case.name.rsplit('.').next().unwrap_or_default();
            case.reason.is_empty() && case.outcome == Outcome::Failed && test == short
        };
        if let Some(case) = cases.iter_mut().find(is_it) {
            case.reason = format!("The program crashed: {why}");
        }
    }
    let given = text(suite, "reason");
    let is_build = given.starts_with("Build failure") || given.starts_with("CMake");
    let cause = cause(&log).filter(|_| is_build);
    let is_bad = matches!(outcome, Outcome::Failed | Outcome::Error);
    Run {
        name: name.to_owned(),
        board: text(suite, "platform").to_owned(),
        outcome,
        reason: match cause {
            // The place stands beside it.
            Some(line) => format!("It cannot be built: {}", without_place(line)),
            None if is_build => "It cannot be built".into(),
            None => given.to_owned(),
        },
        place: cause.and_then(place_of),
        build_seconds: number(suite, "build_time"),
        run_seconds: number(suite, "execution_time"),
        cases,
        log: match cause {
            _ if !is_bad => String::new(),
            Some(line) => errors(&log, line),
            None => end(&log),
        },
    }
}

fn case(value: &Value, test: &str, of_test: Outcome, failures: &[Failure]) -> Case {
    let id = text(value, "identifier");
    let short = id.strip_prefix(test).unwrap_or(id).trim_start_matches('.');
    let outcome = match of_test {
        Outcome::Skipped | Outcome::OnlyBuilt => of_test,
        // Without a state, it was not reached.
        _ => outcome(value).unwrap_or(Outcome::Blocked),
    };
    let own = failures.iter().find(|one| one.is_of(short));
    let own = own.filter(|_| outcome == Outcome::Failed);
    Case {
        name: if short.is_empty() { test } else { short }.to_owned(),
        outcome,
        reason: own.map_or_else(|| text(value, "reason").into(), |one| one.reason.clone()),
        place: own.and_then(|one| one.place.clone()),
        seconds: number(value, "execution_time"),
    }
}

/// The first error of a build. Twister names the last line of the linker, which
/// is often only a warning.
fn cause(log: &str) -> Option<&str> {
    let is_cause = |line: &&str| {
        let marks = ["error: ", "undefined reference", "CMake Error"];
        marks.iter().any(|mark| line.contains(mark)) && !line.contains("ld returned")
    };
    log.lines().find(is_cause).map(str::trim)
}

/// `/app/src/main.c:3:1: error: ...`. A place inside the build helps nobody.
fn place_of(line: &str) -> Option<(PathBuf, u32)> {
    let (place, _) = line.split_once(": ")?;
    let mut parts = place.rsplitn(3, ':');
    let _column = parts.next()?;
    let number = parts.next()?.parse().ok()?;
    let file = PathBuf::from(parts.next()?);
    file.is_absolute().then_some((file, number))
}

/// The test in which the program crashed, and what Zephyr calls the reason.
fn crash(log: &str) -> Option<(&str, String)> {
    let (before, _) = log.split_once("ZEPHYR FATAL ERROR")?;
    let (_, inside) = before.rsplit_once("START - test_")?;
    let mut lines = inside.lines();
    let test = lines.next()?.trim();
    // `E: ***** BUS FAULT *****`, and what it was exactly.
    let mut lines = lines.map(|line| line.trim_start_matches("E:").trim());
    let kind = lines.find(|line| line.starts_with("***"));
    let kind = kind.unwrap_or("fatal error").trim_matches(['*', ' ']);
    let exact = lines.next().filter(|line| !line.starts_with("r0"));
    let kind = kind.to_lowercase();
    Some((
        test,
        exact.map_or(kind.clone(), |why| format!("{kind}, {why}")),
    ))
}

struct Failure {
    function: String,
    reason: String,
    place: Option<(PathBuf, u32)>,
}

impl Failure {
    /// `first.adds` is the function `first_test_adds`. Older versions of Zephyr
    /// can leave out the group.
    fn is_of(&self, case: &str) -> bool {
        match case.rsplit_once('.') {
            Some((group, name)) => self.function == format!("{group}_test_{name}"),
            None => self.function.ends_with(&format!("_test_{case}")),
        }
    }
}

/// `Assertion failed at CMAKE_SOURCE_DIR/src/main.c:12: first_test_wrong: (1 not
/// equal to 3)`, with the words of the programmer in the next line.
fn failures(log: &str, folder: Option<&Path>) -> Vec<Failure> {
    let mut lines = log.lines().peekable();
    let mut found = Vec::new();
    while let Some(line) = lines.next() {
        let Some((_, rest)) = line.split_once("Assertion failed at ") else {
            continue;
        };
        let mut parts = rest.splitn(3, ": ");
        let (place, function) = (parts.next(), parts.next());
        let why = parts.next().unwrap_or_default().trim();
        let own = lines.peek().map(|line| line.trim());
        let own = own.filter(|line| !line.is_empty() && !line.starts_with("FAIL"));
        let place = place.and_then(|place| {
            let (file, line) = place.rsplit_once(':')?;
            let file = match file.strip_prefix("CMAKE_SOURCE_DIR/") {
                Some(inside) => folder?.join(inside),
                None => PathBuf::from(file),
            };
            Some((file, line.parse().ok()?))
        });
        found.push(Failure {
            function: function.unwrap_or_default().to_owned(),
            reason: own.map_or_else(|| why.to_owned(), |own| format!("{own} {why}")),
            place: place.filter(|(file, _)| file.is_absolute()),
        });
    }
    found
}

fn without_place(line: &str) -> &str {
    let message = place_of(line).and_then(|_| line.split_once("error: "));
    message.map_or(line, |(_, message)| message)
}

/// The errors of a build from the first one on, without the progress and the
/// commands of the compiler.
fn errors(log: &str, first: &str) -> String {
    const LONGEST: usize = 1000;
    let lines = log.lines().skip_while(|line| line.trim() != first);
    let lines = lines.filter(|line| !line.starts_with('[') && line.len() < LONGEST);
    let lines: Vec<_> = lines.take(LAST_LINES).collect();
    lines.join("\n")
}

fn end(log: &str) -> String {
    // QEMU says so each time.
    let is_usual = |line: &&str| {
        let usual = [
            "'-mon' is deprecated",
            "has no peer",
            "terminating on signal",
        ];
        line.starts_with("qemu-system") && usual.iter().any(|one| line.contains(one))
    };
    let lines = log.trim_end().lines().filter(|line| !is_usual(line));
    let lines: Vec<_> = lines.collect();
    let last = &lines[lines.len().saturating_sub(LAST_LINES)..];
    last.join("\n").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;
    use serde_json::json;

    fn write(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_tests_and_makes_the_first_one() {
        let folder = folder("twister");
        assert_eq!(find(&folder), []);
        let source = create_first(&folder).unwrap();
        fs::write(&source, "mine").unwrap();
        let why = create_first(&folder).unwrap_err();
        assert!(why.contains("nothing in it is replaced"), "{why}");
        assert_eq!(fs::read_to_string(source).unwrap(), "mine");
        for place in ["twister-out/x", "build/x", "build-release/x", "zephyr/x"] {
            write(
                &folder,
                &format!("{place}/testcase.yaml"),
                "tests:\n  a.b:\n",
            );
        }
        // Another repository of the same workspace.
        write(&folder, "zephyr/.git/HEAD", "");
        write(&folder, "builder/tests.yaml", "tests:\n  a.new: {}\n");
        // Twister reads only one file of a folder.
        write(&folder, "builder/sample.yaml", "tests:\n  a.sample: {}\n");
        let found = find(&folder);
        let names: Vec<_> = found.iter().map(|test| test.name.as_str()).collect();
        assert_eq!(names, ["a.new", "app.first"]);
        assert_eq!(found[1].folder, folder.join(FIRST));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn gives_twister_no_folder_twice() {
        let test = |folder: &str| Test {
            name: String::new(),
            folder: folder.into(),
        };
        let tests = ["/a/tests/b", "/a/tests", "/a/tests-of-c", "/a/tests"].map(test);
        assert_eq!(roots(&tests), ["/a/tests", "/a/tests-of-c"].map(Path::new));
    }

    #[test]
    fn reads_names_of_scenarios() {
        let text = "common:\n  tags: x\ntests:\n  # one\n  a.b:\n    tags: y\n    c: d\n\n  \"e.f\": {}\nother:\n  g: h\n";
        assert_eq!(names(text), ["a.b", "e.f"]);
    }

    #[test]
    fn chooses_a_board_that_can_run_the_tests() {
        let folder = folder("twister-boards");
        let board = |name: &str, text: &str| {
            write(&folder, &format!("zephyr/boards/{name}.yaml"), text);
        };
        // As Zephyr 3.7 writes it, which has no `mps2/an386`.
        board("arm/mps2/a", "identifier: mps2/an385\nsimulation: qemu\n");
        board(
            "qemu/cortex_m0/c",
            "identifier: qemu_cortex_m0\nsimulation: qemu\n",
        );
        board(
            "arm/mps2/b",
            "identifier: mps2/an521/cpu0\nsimulation:\n  - name: qemu\n  - name: armfvp\ntoolchain:\n  - name: x\n",
        );
        board(
            "arm/mps2/d",
            "identifier: mps2/an500\nsimulation:\n  - name: armfvp\n    exec: FVP\n",
        );
        board(
            "native/native_sim/e",
            "identifier: native_sim\nsimulation:\n  - name: native\n",
        );
        board(
            "nordic/nrf52dk/f",
            "identifier: nrf52dk/nrf52832\narch: arm\n",
        );
        let mut project = Project::default();
        let choose = |project: &Project, wanted: &str, system: &str| {
            choose_board(&folder, &folder, project, wanted, system)
        };

        let place = choose(&project, "", "macos").unwrap();
        assert_eq!((place.board.as_str(), place.runs), ("mps2/an385", true));
        assert!(place.note.contains("names no board"), "{}", place.note);

        project.target.board = "nrf52dk@1.0/nrf52832".into();
        write(&folder, "build/zephyr/.config", "CONFIG_CPU_CORTEX_M33=y\n");
        let place = choose(&project, "", "macos").unwrap();
        assert_eq!(
            (place.board.as_str(), place.runs),
            ("mps2/an521/cpu0", true)
        );
        assert!(
            place.note.contains("nrf52832 is not emulated"),
            "{}",
            place.note
        );
        let place = choose(&project, "nrf52dk/nrf52832", "macos").unwrap();
        assert!(!place.runs && place.note.contains("only built"));
        assert!(!choose(&project, "mps2/an500", "macos").unwrap().runs);

        project.target.board = "qemu_cortex_m0/nrf51822".into();
        let place = choose(&project, "", "macos").unwrap();
        assert_eq!(
            (place.board.as_str(), place.note.as_str()),
            ("qemu_cortex_m0/nrf51822", "")
        );

        project.target.board = "native_sim/native/64".into();
        let place = choose(&project, "", "linux").unwrap();
        assert!(place.board.starts_with("native_sim") && place.note.is_empty());
        let place = choose(&project, "", "macos").unwrap();
        assert!(place.board.starts_with("mps2") && place.note.contains("only on Linux"));
        assert!(choose(&project, "native_sim", "windows").is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    fn place(runs: bool) -> Place {
        Place {
            real: false,
            board: "mps2/an386".into(),
            runs,
            note: String::new(),
        }
    }

    fn suite(name: &str, status: &str, cases: &[(&str, &str)]) -> Value {
        let cases = cases.iter().map(|(case, status)| {
            json!({"identifier": format!("{name}.{case}"), "status": status, "execution_time": "0.25"})
        });
        json!({"name": name, "platform": "mps2/an386", "status": status, "runnable": true,
               "execution_time": "1.50", "build_time": "2.00", "testcases": cases.collect::<Vec<_>>()})
    }

    fn report(suites: &[Value]) -> Vec<Run> {
        read(&json!({ "testsuites": suites }).to_string(), &[]).unwrap()
    }

    #[test]
    fn counts_what_passed() {
        let cases = [("first.adds", "passed"), ("first.later", "skipped")];
        let runs = report(&[
            suite("app.first", "passed", &cases),
            suite("app.old", "passed", &[]),
        ]);
        let counts = Counts::of(&runs);
        assert_eq!((counts.passed, counts.skipped), (2, 1));
        assert!(counts.is_success());
        assert_eq!(why_nothing_ran(&runs, &place(true)), None);
        assert_eq!((runs[0].build_seconds, runs[0].run_seconds), (2.0, 1.5));
        assert_eq!(
            (runs[0].cases[0].name.as_str(), runs[0].cases[0].seconds),
            ("first.adds", 0.25)
        );
    }

    /// Twister itself ends without an error in all of these.
    #[test]
    fn nothing_that_did_not_run_counts_as_passed() {
        let mut filtered = suite("app.a", "filtered", &[("a", "filtered")]);
        filtered["reason"] = "Not in testsuite platform allow list".into();
        // Zephyr 3.7 calls it passed.
        let mut built = suite("app.b", "passed", &[("b", "None")]);
        built["runnable"] = false.into();
        let skipped = suite("app.c", "passed", &[("c", "skipped")]);
        let is_success =
            |suite: &Value| Counts::of(&report(std::slice::from_ref(suite))).is_success();
        assert!(!is_success(&filtered) && !is_success(&built) && !is_success(&skipped));
        assert!(!Counts::of(&[]).is_success());

        let why = |suites: &[Value], runs| why_nothing_ran(&report(suites), &place(runs)).unwrap();
        assert!(why(&[filtered], true).contains("allow list"));
        let text = why(std::slice::from_ref(&built), false);
        assert!(text.contains("only built"), "{text}");
        assert!(why(&[], true).contains("found none"));
        let runs = report(&[built]);
        assert_eq!(runs[0].outcome, Outcome::OnlyBuilt);
        assert_eq!(runs[0].cases[0].outcome, Outcome::OnlyBuilt);
    }

    /// As an nRF52-DK printed it.
    #[test]
    fn tells_why_the_program_crashed() {
        let log = "START - test_wrong\r\n FAIL - test_wrong in 0.010 seconds\r\n\
                   START - test_z_crash\r\nE: ***** BUS FAULT *****\r\n\
                   E:   Imprecise data bus error\r\nE: r0/a1:  0x00000000\r\n\
                   E: >>> ZEPHYR FATAL ERROR 0: CPU exception on CPU 0\r\n";
        let cases = [("first.wrong", "failed"), ("first.z_crash", "failed")];
        let mut failed = suite("app.first", "failed", &cases);
        failed["log"] = log.into();
        let runs = report(&[failed]);
        assert_eq!(runs[0].cases[0].reason, "");
        assert_eq!(
            runs[0].cases[1].reason,
            "The program crashed: bus fault, Imprecise data bus error"
        );
    }

    /// Only that of the project is known to be on the desk.
    #[test]
    fn a_device_is_the_board_of_the_project() {
        let folder = std::env::temp_dir();
        let mut project = Project::default();
        project.target.board = "nrf52dk/nrf52832".into();
        let place = choose_device(&folder, &project, "").unwrap();
        assert!(place.runs && place.real);
        assert_eq!(place.board, "nrf52dk/nrf52832");
        let other = choose_device(&folder, &project, "nrf5340dk/nrf5340/cpuapp");
        assert!(other.unwrap_err().contains("choose it in Project settings"));
        project.target.board = "qemu_cortex_m3".into();
        assert!(choose_device(&folder, &project, "").is_err());
    }

    #[test]
    fn tells_which_test_twister_left_out() {
        let test = Test {
            name: "app.lost".into(),
            folder: PathBuf::new(),
        };
        let runs = read(r#"{"testsuites": []}"#, &[test]).unwrap();
        assert_eq!(
            (runs[0].name.as_str(), runs[0].outcome),
            ("app.lost", Outcome::Error)
        );
        assert!(!Counts::of(&runs).is_success());
        assert!(read("{}", &[]).is_err());
    }

    #[test]
    fn tells_why_and_where_a_test_failed() {
        let log = "START - test_wrong\r\n\r\n    Assertion failed at CMAKE_SOURCE_DIR/src/main.c:5: \
                   other_test_wrong: false is false\r\n\r\n FAIL - test_wrong in 0.001 seconds\r\n\
                   START - test_wrong\r\n\r\n    Assertion failed at CMAKE_SOURCE_DIR/src/main.c:12: \
                   first_test_wrong: (1 + 1 not equal to 3)\r\none and one is not three\r\n \
                   FAIL - test_wrong in 0.001 seconds\r\n\r\nqemu-system-arm: warning: nic x has no peer\n";
        let cases = [
            ("first.adds", "passed"),
            ("first.wrong", "failed"),
            ("other.wrong", "failed"),
            ("first.later", "None"),
        ];
        let mut failed = suite("app.first", "failed", &cases);
        failed["reason"] = "Testsuite failed".into();
        failed["log"] = log.into();
        // As Zephyr 3.7 names it.
        failed["name"] = "../app/tests/first/app.first".into();
        let source = std::env::temp_dir();
        let tests = [Test {
            name: "app.first".into(),
            folder: source.clone(),
        }];
        let runs = read(&json!({"testsuites": [failed]}).to_string(), &tests).unwrap();
        let run = &runs[0];
        assert_eq!(
            (run.name.as_str(), run.outcome),
            ("app.first", Outcome::Failed)
        );
        assert_eq!(
            run.cases[1].reason,
            "one and one is not three (1 + 1 not equal to 3)"
        );
        assert_eq!(run.cases[1].place, Some((source.join("src/main.c"), 12)));
        assert_eq!(run.cases[2].reason, "false is false");
        assert_eq!(run.cases[3].outcome, Outcome::Blocked);
        assert!(run.log.ends_with("in 0.001 seconds"), "{}", run.log);
        assert!(!Counts::of(&runs).is_success());
    }

    #[test]
    fn tells_why_a_test_cannot_be_built() {
        let file = std::env::temp_dir().join("main.c");
        let log = format!(
            "-- Configuring done\n[1/9] Building C object\n{}:3:1: error: unknown type name 'x'\n\
             \x20   3 | x y;\n[2/9] Building C object\ncollect2: error: ld returned 1 exit status\n",
            file.display()
        );
        let mut broken = suite("app.build", "error", &[("a", "blocked")]);
        broken["reason"] = "Build failure - ld.bfd: warning: RWX".into();
        broken["log"] = log.into();
        let runs = report(&[broken]);
        assert_eq!(runs[0].reason, "It cannot be built: unknown type name 'x'");
        assert_eq!(runs[0].place, Some((file, 3)));
        assert!(runs[0].log.contains("x y;") && !runs[0].log.contains("Building"));
        let counts = Counts::of(&runs);
        assert_eq!(
            (counts.errors, counts.blocked, counts.is_success()),
            (1, 1, false)
        );
        // Its error is told, not that nothing ran.
        assert_eq!(why_nothing_ran(&runs, &place(true)), None);
    }
}
