//! Runs the tests of a Zephyr project with Zephyr's own program Twister.

use std::{
    env::consts::OS,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::AtomicBool, atomic::Ordering, mpsc::SyncSender},
    thread,
    time::Instant,
};

use api::{
    ProjectTest, ProjectTests, SourceLine, TestBoard, TestCase, TestCounts, TestOutcome,
    TestReport, TestSuite,
};
use project::{
    Project, System,
    zephyr::twister::{self, Counts, Outcome, Place, Run, Test},
};
use tools::Tool;

use crate::{
    Error, Result,
    build::{self, Kind, Running},
    device::Device,
    error, open,
    server::{ClientId, Incoming},
    test_writer,
};

pub fn list(folder: &Path, project: &Project) -> Result<ProjectTests> {
    let workspace = workspace(folder)?;
    let place = twister::choose_board(&workspace, folder, project, "", OS);
    let device = twister::choose_device(folder, project, "").ok();
    let device = device.filter(|_| twister::can_use_device(&workspace));
    let tests = twister::find(folder).into_iter();
    let (board, problem) = match place {
        Ok(place) => (Some(board(place)), String::new()),
        Err(why) => (None, why),
    };
    Ok(ProjectTests {
        tests: tests
            .map(|test| ProjectTest {
                folder: shown(folder, &test.folder),
                name: test.name,
            })
            .collect(),
        board,
        problem,
        boards: twister::boards_to_run(&workspace, folder, project, OS),
        device: device.map(|place| place.board),
    })
}

/// Answers with the source of the new test.
pub fn create(folder: &Path) -> Result<String> {
    is_zephyr(folder)?;
    let source = twister::create_first(folder).map_err(Error)?;
    Ok(shown(folder, &source))
}

fn is_zephyr(folder: &Path) -> Result<()> {
    match project::system(folder) {
        System::Zephyr => Ok(()),
        _ => error("only projects of Zephyr have tests that Blinkwright can run so far"),
    }
}

fn workspace(folder: &Path) -> Result<PathBuf> {
    is_zephyr(folder)?;
    match tools::zephyr_workspace(folder) {
        Some(workspace) => Ok(workspace),
        // It says which version is missing.
        None => Err(tools::zephyr(folder, None).map_or_else(Error::from, |_| {
            Error("Zephyr was not found. Install it in Project settings".into())
        })),
    }
}

fn shown(folder: &Path, path: &Path) -> String {
    let path = path.strip_prefix(folder).unwrap_or(path);
    match path.to_string_lossy().replace('\\', "/") {
        path if path.is_empty() => ".".into(),
        path => path,
    }
}

fn board(place: Place) -> TestBoard {
    TestBoard {
        name: place.board,
        runs: place.runs,
        real: place.real,
        note: place.note,
    }
}

/// What somebody wants to run.
pub(crate) struct Wanted {
    pub folder: PathBuf,
    pub project: Project,
    /// The compiler from the settings.
    pub compiler: Option<PathBuf>,
    /// All tests if there are none.
    pub names: Vec<String>,
    /// The fitting one without this.
    pub board: String,
    /// The serial port of a real board that runs them.
    pub device: Option<Device>,
}

/// Before anybody loses the serial port or the session.
pub(crate) fn check_device(folder: &Path, project: &Project, wanted: &str) -> Result<()> {
    twister::choose_device(folder, project, wanted).map_err(Error)?;
    if !twister::can_use_device(&workspace(folder)?) {
        return error(
            "tests on a device need a newer Zephyr, such as version 4.4 or the nRF Connect SDK \
             3.4. Choose it in Project settings, or run the tests on an emulated board",
        );
    }
    let chip = &project.target.chip;
    if chip.is_empty() {
        return error("the chip is not known yet. Build the project once, then run the tests");
    }
    if project::esp_target(chip).is_some() {
        return error("tests on an ESP32 do not work yet. Run them on an emulated board");
    }
    if project.debug.probe == "emulator" {
        return error(
            "the project uses the emulated chip. Choose the probe of the device in Project \
             settings, or run the tests without the device",
        );
    }
    // Before minutes of building.
    open::find(project)?;
    Ok(())
}

impl Wanted {
    /// Runs in the background. The worker gets the output, and the report at
    /// the end.
    pub fn start(self, client: ClientId, id: u64, worker: SyncSender<Incoming>) -> Running {
        let (running, stop) = Running::new(client, Kind::Tests);
        thread::spawn(move || {
            let report = Job::new(self).and_then(|job| job.run(&worker, &stop));
            worker.send(Incoming::Tested(client, id, report)).ok();
        });
        running
    }
}

struct Job {
    folder: PathBuf,
    compiler: Option<PathBuf>,
    tests: Vec<Test>,
    /// Only some of them, so Twister gets their names.
    is_choice: bool,
    place: Place,
    device: Option<Device>,
}

/// What Twister printed is not enough to know how it ended.
struct Ended {
    success: bool,
    output: String,
}

impl Job {
    fn new(wanted: Wanted) -> Result<Self> {
        let (folder, names) = (&wanted.folder, &wanted.names);
        let board = wanted.board.as_str();
        let workspace = workspace(folder)?;
        let mut tests = twister::find(folder);
        if tests.is_empty() {
            return error(
                "this project has no tests yet. Create a first one, or write a testcase.yaml \
                 beside the program of a test",
            );
        }
        if let Some(name) = names
            .iter()
            .find(|name| !tests.iter().any(|t| t.name == **name))
        {
            return error(format!(
                "there is no test {name}. List the tests to see their names"
            ));
        }
        tests.retain(|test| names.is_empty() || names.contains(&test.name));
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "_-./@".contains(c);
        if board.starts_with('-') || !board.chars().all(is_plain) {
            return error(format!(
                "{board} is no name of a board. List the boards of Zephyr"
            ));
        }
        let place = match wanted.device {
            Some(_) => twister::choose_device(folder, &wanted.project, board),
            None => twister::choose_board(&workspace, folder, &wanted.project, board, OS),
        };
        let place = place.map_err(Error)?;
        let is_computer = place.board.starts_with("native_");
        if place.runs && !place.real && !is_computer && tools::find(Tool::Emulator, None).is_none()
        {
            return error(format!(
                "QEMU is not installed, and the tests need it to run without a board. Install it \
                 first, see {}",
                Tool::Emulator.website()
            ));
        }
        Ok(Self {
            tests,
            is_choice: !names.is_empty(),
            place,
            folder: wanted.folder,
            compiler: wanted.compiler,
            device: wanted.device,
        })
    }

    fn run(&self, worker: &SyncSender<Incoming>, stop: &AtomicBool) -> Result<TestReport> {
        let begin = Instant::now();
        let tell = |text: String| worker.send(Incoming::Output(text)).ok();
        if !self.place.note.is_empty() {
            tell(format!("{}\n", self.place.note));
        }
        let output = self.folder.join(twister::OUTPUT);
        let results = output.join("twister.json");
        // Those of an earlier run must not look like new ones.
        if let Err(why) = fs::remove_file(&results)
            && why.kind() != std::io::ErrorKind::NotFound
        {
            return error(format!(
                "cannot remove {}. {}",
                results.display(),
                storage::explain(&why)
            ));
        }
        fs::remove_file(output.join(test_writer::PROBLEM)).ok();
        let ended = self.call(worker, stop)?;
        // Git takes none of it, without a change of the user's own files.
        if output.is_dir() {
            fs::write(output.join(".gitignore"), "*\n").ok();
        }
        let runs = match fs::read_to_string(&results) {
            Ok(text) => twister::read(&text, &self.tests).map_err(Error)?,
            Err(_) => Vec::new(),
        };
        let mut report = self.report(runs, &ended);
        report.seconds = begin.elapsed().as_secs_f32();
        Ok(report)
    }

    fn call(&self, worker: &SyncSender<Incoming>, stop: &AtomicBool) -> Result<Ended> {
        let mut environment =
            build::environment(&self.folder, self.compiler.as_deref(), Some(stop))?;
        if tools::twister_packages().is_none() {
            let text = "Installing the Python packages that Twister needs, only once…\n";
            worker.send(Incoming::Output(text.into())).ok();
            let installed = tools::install_twister(&environment, || !stop.load(Ordering::Acquire));
            if stop.load(Ordering::Acquire) {
                return Ok(Ended {
                    success: false,
                    output: String::new(),
                });
            }
            installed.map_err(|why| {
                Error(format!(
                    "The Python packages that Twister needs were not installed. Check the \
                     connection to the internet and try again. {why}"
                ))
            })?;
        }
        if let Some(packages) = tools::twister_packages() {
            let own = std::env::var_os("PYTHONPATH").unwrap_or_default();
            let all = [packages].into_iter().chain(std::env::split_paths(&own));
            if let Ok(path) = std::env::join_paths(all) {
                environment.variables.push(("PYTHONPATH".into(), path));
            }
        }
        // Without it, older versions run nothing on Windows.
        if cfg!(windows)
            && let Some(qemu) = tools::find(Tool::Emulator, None)
            && let Some(programs) = qemu.parent()
        {
            let entry = ("QEMU_BIN_PATH".into(), programs.into());
            environment.variables.push(entry);
        }
        let mut command = Command::new(build::west(&environment));
        command.args(self.arguments());
        if let Some(device) = &self.device {
            command.args(self.on(device)?);
        }
        let names: Vec<_> = command
            .get_args()
            .map(|one| one.to_string_lossy())
            .collect();
        let text = format!("$ west {}\n", names.join(" "));
        worker.send(Incoming::Output(text)).ok();
        let compiler = self.compiler.as_deref();
        let stop = Some(stop);
        let (success, output) = build::run(
            &self.folder,
            command,
            compiler,
            &environment,
            worker,
            stop,
            None,
        );
        Ok(Ended {
            success,
            output: output.text,
        })
    }

    /// Blinkwright writes the tests, because the tools that Zephyr would take
    /// have to be installed, and do not know who uses the probe.
    fn on(&self, device: &Device) -> Result<Vec<String>> {
        let own = std::env::current_exe()?;
        let folder = std::path::absolute(&self.folder)?;
        Ok(vec![
            "--device-testing".into(),
            "--device-serial".into(),
            device.port.clone(),
            "--device-serial-baud".into(),
            device.baud.to_string(),
            "--flash-command".into(),
            test_writer::command(&own, &folder),
        ])
    }

    fn arguments(&self) -> Vec<String> {
        let mut arguments = vec!["twister".to_owned()];
        for root in twister::roots(&self.tests) {
            arguments.extend(["-T".into(), root.display().to_string()]);
        }
        if self.is_choice {
            let names = self.tests.iter().map(|test| test.name.clone());
            arguments.extend(names.flat_map(|name| ["-s".into(), name]));
        }
        if project::zephyr::board::needs_root(&self.folder) {
            let boards = self.folder.join("boards").display().to_string();
            arguments.extend(["-A".into(), boards]);
        }
        arguments.extend(["-p".into(), self.place.board.clone()]);
        let output = self.folder.join(twister::OUTPUT).display().to_string();
        arguments.extend(["-O".into(), output]);
        // One line for each test, and the reason why one is left out.
        let rest = [
            "-c",
            "-v",
            "--disable-warnings-as-errors",
            "--report-filtered",
        ];
        arguments.extend(rest.map(str::to_owned));
        arguments
    }

    fn report(&self, runs: Vec<Run>, ended: &Ended) -> TestReport {
        let counts = Counts::of(&runs);
        let is_complete = ended.success || counts.is_broken();
        let not_written = self
            .device
            .as_ref()
            .and_then(|_| test_writer::problem(&self.folder));
        let problem = match is_complete {
            _ if not_written.is_some() => not_written.unwrap_or_default(),
            // Each test tells itself why it failed.
            true => twister::why_nothing_ran(&runs, &self.place).unwrap_or_default(),
            false => format!("Twister did not finish: {}", last_error(&ended.output)),
        };
        TestReport {
            cancelled: false,
            success: ended.success && counts.is_success(),
            seconds: 0.0,
            board: board(self.place.clone()),
            counts: TestCounts {
                passed: counts.passed,
                failed: counts.failed,
                errors: counts.errors,
                blocked: counts.blocked,
                skipped: counts.skipped,
                only_built: counts.only_built,
            },
            suites: runs.into_iter().map(suite).collect(),
            problem,
            output: twister::OUTPUT.into(),
        }
    }
}

/// Twister marks its own errors, and Python ends with the reason.
fn last_error(output: &str) -> String {
    let lines = output.lines().map(str::trim);
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    let marked = lines.iter().filter_map(|line| line.split_once("ERROR "));
    let marked: Vec<_> = marked
        .map(|(_, why)| for_people(why.trim_start_matches([' ', '-'])))
        .collect();
    match marked.is_empty() {
        true => lines
            .last()
            .map_or("it gave no reason", |line| *line)
            .into(),
        false => marked.join(". "),
    }
}

/// Without objects of Python, such as `<yaml._yaml.Mark object at 0x1089b8cc0>, `.
fn for_people(text: &str) -> String {
    let mut parts = text.split('<');
    let mut kept = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match part.split_once('>') {
            Some((inside, rest)) if inside.contains(" object at 0x") => {
                kept.push_str(rest.trim_start_matches([',', ' ']));
            }
            _ => kept.extend(["<", part]),
        }
    }
    kept
}

fn outcome(outcome: Outcome) -> TestOutcome {
    match outcome {
        Outcome::Passed => TestOutcome::Passed,
        Outcome::Failed => TestOutcome::Failed,
        Outcome::Error => TestOutcome::Error,
        Outcome::Blocked => TestOutcome::Blocked,
        Outcome::Skipped => TestOutcome::Skipped,
        Outcome::OnlyBuilt => TestOutcome::OnlyBuilt,
    }
}

fn suite(run: Run) -> TestSuite {
    let place = |place: Option<(PathBuf, u32)>| place.map(|(file, line)| SourceLine { file, line });
    let cases = run.cases.into_iter().map(|case| TestCase {
        name: case.name,
        outcome: outcome(case.outcome),
        reason: case.reason,
        place: place(case.place),
        seconds: case.seconds,
    });
    TestSuite {
        cases: cases.collect(),
        name: run.name,
        board: run.board,
        outcome: outcome(run.outcome),
        reason: run.reason,
        place: place(run.place),
        build_seconds: run.build_seconds,
        run_seconds: run.run_seconds,
        log: run.log,
    }
}

#[cfg(test)]
mod tests {
    use super::last_error;

    #[test]
    fn tells_why_twister_did_not_begin() {
        let output = "INFO    - Using Ninja..\nERROR   - /app/tests/first: can't load (skipping): \
                      ParserError('while parsing', <yaml._yaml.Mark object at 0x1>, 'no key', \
                      <yaml._yaml.Mark object at 0x2>)\nERROR   - Found 1 errors\n";
        assert_eq!(
            last_error(output),
            "/app/tests/first: can't load (skipping): ParserError('while parsing', 'no key', ). \
             Found 1 errors"
        );
        let missing = "Traceback\n  x\nModuleNotFoundError: No module named 'ply'\n\n";
        assert_eq!(
            last_error(missing),
            "ModuleNotFoundError: No module named 'ply'"
        );
        assert_eq!(last_error(""), "it gave no reason");
    }
}
