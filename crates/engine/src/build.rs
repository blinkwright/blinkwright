//! Runs the build command of a project and understands the compiler's output.

use std::{
    collections::HashMap,
    io::{self, BufRead as _, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};

use api::{BoardEntry, BuildReport, Problem};
use project::{Project, System};
use settings::hooks::{FailurePolicy, Stage};
use tools::Environment;

use crate::{
    Result, error, explain,
    server::{ClientId, Incoming},
};

/// A command of the project, which runs in the background.
pub(crate) struct Job {
    pub folder: PathBuf,
    pub command: String,
    /// The compiler from the settings.
    pub compiler: Option<PathBuf>,
    /// Who waits for the end.
    pub client: ClientId,
    pub id: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Build,
    /// Nobody else gets their results, so they end with their client.
    Tests,
    /// Asks or updates a device over its serial port. It goes on without its client: a device that
    /// restarted must still be told to keep the new program.
    Device,
}

pub(crate) struct Running {
    pub owner: ClientId,
    stop: Arc<AtomicBool>,
    pub kind: Kind,
}

impl Running {
    /// Also gives what tells the job to stop.
    pub fn new(owner: ClientId, kind: Kind) -> (Self, Arc<AtomicBool>) {
        let stop: Arc<AtomicBool> = Arc::default();
        let running = Self {
            owner,
            stop: stop.clone(),
            kind,
        };
        (running, stop)
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// How a build ended.
#[derive(Default)]
struct Outcome {
    success: bool,
    problems: Vec<Problem>,
    can_allow_long_paths: bool,
}

impl Job {
    /// Builds. The worker gets the output and at the end the report.
    pub fn build(self, worker: SyncSender<Incoming>) -> Running {
        let job = Running {
            owner: self.client,
            stop: Arc::default(),
            kind: Kind::Build,
        };
        let stop = job.stop.clone();
        thread::spawn(move || {
            let begin = Instant::now();
            let recorder = versions::Recorder::start(&self.folder);
            let outcome = self.run(&worker, Some(&stop));
            if outcome.success {
                self.remember(recorder, &worker);
            }
            let report = BuildReport {
                cancelled: false,
                success: outcome.success,
                seconds: begin.elapsed().as_secs_f32(),
                problems: outcome.problems,
                can_allow_long_paths: outcome.can_allow_long_paths,
            };
            worker
                .send(Incoming::Built(self.client, self.id, report))
                .ok();
        });
        job
    }

    /// Notes from which commit the program was built. A failure does not
    /// change that the build worked.
    fn remember(&self, recorder: versions::Recorder, worker: &SyncSender<Incoming>) {
        let project = project::Project::load(&self.folder).ok();
        let program = project.and_then(|project| project::program_file(&self.folder, &project));
        let Some(program) = program else { return };
        if let Err(error) = recorder.finish(&program) {
            let text = format!("The commit of this build was not noted: {error}\n");
            worker.send(Incoming::Output(text)).ok();
        }
    }

    /// Writes the program with the tools of the framework. `port` was open, and
    /// will be again.
    pub fn flash(self, worker: SyncSender<Incoming>, port: Option<String>) {
        thread::spawn(move || {
            let success = self.run(&worker, None).success;
            #[cfg(windows)]
            let success = success || self.copy_to_drive(&worker);
            if let Some(port) = port.filter(|_| success) {
                wait_for_port(&port);
            }
            worker
                .send(Incoming::Written(self.client, self.id, success))
                .ok();
        });
    }

    /// Writes a Pico without `picotool`, which has no driver here for the RP2040.
    #[cfg(windows)]
    fn copy_to_drive(&self, worker: &SyncSender<Incoming>) -> bool {
        if project::system(&self.folder) != System::Pico {
            return false;
        }
        let tell = |text: String| worker.send(Incoming::Output(text)).ok();
        let written = (|| {
            let Some(drive) = crate::uf2::find()? else {
                return Ok(false);
            };
            tell(format!(
                "Windows has no driver for picotool here, and none is needed: the program is \
                 copied to the drive {} of the board.\n",
                drive.display()
            ));
            let project = project::Project::load(&self.folder).unwrap_or_default();
            let program = project::resolve_program(&self.folder, &project).map_err(crate::Error)?;
            let Some(program) = program else {
                return error("No built program found. Build the project first.");
            };
            let name = format!("blinkwright-{}.uf2", std::process::id());
            let file = std::env::temp_dir().join(name);
            let env = environment(&self.folder, self.compiler.as_deref(), None)
                .map_err(|problem| crate::Error(problem.to_string()))?;
            let mut convert = Command::new("picotool");
            convert
                .args(["uf2", "convert", "--quiet"])
                .args([&program, &file]);
            let compiler = self.compiler.as_deref();
            let (converted, _) = run(&self.folder, convert, compiler, &env, worker, None, None);
            let copied = match converted {
                true => crate::uf2::copy(&file, &drive),
                false => error("picotool could not convert the program for the drive"),
            };
            std::fs::remove_file(&file).ok();
            copied.map(|()| true)
        })();
        match written {
            Ok(true) => {
                tell("Written. The board has started the program.\n".into());
                true
            }
            Ok(false) => false,
            Err(problem) => {
                tell(format!("{problem}\n"));
                false
            }
        }
    }

    fn run(&self, worker: &SyncSender<Incoming>, stop: Option<&AtomicBool>) -> Outcome {
        let result = (|| {
            let hooks = if stop.is_some() {
                settings::hooks::Hooks::load(&self.folder)?
            } else {
                Default::default()
            };
            let env = environment(&self.folder, self.compiler.as_deref(), stop)?;
            Ok::<_, io::Error>(self.stages(worker, stop, &env, &hooks))
        })();
        result.unwrap_or_else(|error| {
            worker.send(Incoming::Output(format!("{error}\n"))).ok();
            Outcome::default()
        })
    }

    fn stages(
        &self,
        worker: &SyncSender<Incoming>,
        stop: Option<&AtomicBool>,
        env: &Environment,
        hooks: &settings::hooks::Hooks,
    ) -> Outcome {
        let mut problems = Vec::new();
        let mut can_allow_long_paths = false;
        if !self.run_hooks("Pre-build", &hooks.before, worker, stop, env, &mut problems) {
            return Outcome {
                problems,
                ..Outcome::default()
            };
        }
        let mut command = self.command.clone();
        if stop.is_some()
            && let Some(fresh) = crate::fresh::command(
                &self.folder,
                &command,
                &env.search_path(self.compiler.as_deref()),
                env,
            )
        {
            worker.send(Incoming::Output(fresh.reason)).ok();
            command = fresh.command;
        }
        worker.send(Incoming::Output(format!("$ {command}\n"))).ok();
        let (built, output) = run(
            &self.folder,
            shell(&command),
            self.compiler.as_deref(),
            env,
            worker,
            stop,
            None,
        );
        if !crate::explain::is_make_missing(&output.text) {
            self.note_calls(stop, env, worker);
        }
        let mut diagnostics = output.problems;
        if let Some(hint) = diagnostics.iter().find_map(hint) {
            worker.send(Incoming::Output(hint)).ok();
        }
        if built {
            tools::note_missing_modules(&self.folder, &[]);
            let project = Project::load(&self.folder)
                .unwrap_or_default()
                .with_profile();
            if let Some(name) = project::zephyr::images::never_started(&self.folder, &project) {
                let text = format!(
                    "The program {name} will be on the chip, but nothing starts its core. Switch \
                     this on in the program of the main core, for example with the snippet \
                     nordic-flpr: add `set({}_SNIPPET nordic-flpr CACHE STRING \"\" FORCE)` to sysbuild.cmake.\n",
                    self.folder.file_name().unwrap_or_default().display()
                );
                worker.send(Incoming::Output(text)).ok();
            }
        } else {
            can_allow_long_paths = crate::explain::can_allow_long_paths(&self.folder, &output.text);
            self.explain(&output.text, &mut diagnostics, worker);
        }
        problems.extend(diagnostics);
        let success =
            built && self.run_hooks("Post-build", &hooks.after, worker, stop, env, &mut problems);
        Outcome {
            success,
            problems,
            can_allow_long_paths,
        }
    }

    /// Makefiles tell nobody how they call the compiler. Code assistance and the
    /// checks need it, also if the build failed.
    fn note_calls(
        &self,
        stop: Option<&AtomicBool>,
        env: &Environment,
        worker: &SyncSender<Incoming>,
    ) {
        if stop.is_some_and(|stop| stop.load(Ordering::Acquire))
            || project::makefile::file(&self.folder).is_none()
        {
            return;
        }
        let Some(command) = project::makefile::dry_run(&self.command) else {
            return;
        };
        let mut shell = shell(&command);
        env.apply(
            &mut shell,
            tools::search_path_for_builds(self.compiler.as_deref()),
        );
        shell.current_dir(&self.folder).env("LC_ALL", "C");
        let noted = crate::discovery::query(&mut shell, stop)
            .and_then(|output| self.write_calls(&String::from_utf8_lossy(&output.stdout)));
        let text = match noted {
            Ok(true) => return,
            Ok(false) => {
                "This command compiles nothing. If the makefile lists targets above, name \
                          one in the build command, for example `make all`: Project settings → \
                          Build and start.\n"
                    .to_owned()
            }
            Err(error) => {
                format!("Code assistance does not know the calls of this build: {error}\n")
            }
        };
        worker.send(Incoming::Output(text)).ok();
    }

    /// Whether make builds something at all.
    fn write_calls(&self, output: &str) -> io::Result<bool> {
        let calls = project::makefile::calls(&self.folder, output);
        let project = project::Project::load(&self.folder).unwrap_or_default();
        let program = project::program_file(&self.folder, &project);
        if calls.is_empty() {
            return Ok(program.is_some());
        }
        let entry = |call: &project::makefile::Call| {
            serde_json::json!({
                "directory": call.folder,
                "file": call.file,
                "arguments": call.arguments,
            })
        };
        let entries: Vec<_> = calls.iter().map(entry).collect();
        let beside = program.as_deref().and_then(Path::parent);
        let beside = beside.filter(|parent| *parent != self.folder);
        let build = beside.map_or_else(|| self.folder.join("build"), Path::to_owned);
        let path = build.join("compile_commands.json");
        let text = serde_json::to_string_pretty(&entries)?;
        // clangd reads everything again if the file is newer.
        if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
            return Ok(true);
        }
        std::fs::create_dir_all(&build)?;
        std::fs::write(path, text).map(|()| true)
    }

    /// Adds what to do to the messages of the build.
    fn explain(&self, output: &str, problems: &mut Vec<Problem>, worker: &SyncSender<Incoming>) {
        let workspace = tools::zephyr_workspace(&self.folder);
        let mut found = match project::system(&self.folder) {
            System::Zephyr => explain::zephyr(&self.folder, workspace.as_deref(), output),
            _ => explain::Explained::default(),
        };
        for hint in explain::other(&self.folder, output) {
            if !found.hints.contains(&hint) {
                found.hints.push(hint);
            }
        }
        tools::note_missing_modules(&self.folder, &found.modules);
        let mut text = String::new();
        for problem in found.problems.iter().filter(|problem| problem.error) {
            let file = problem
                .file
                .strip_prefix(&self.folder)
                .unwrap_or(&problem.file);
            let (file, message) = (file.display(), &problem.message);
            text.push_str(&format!("  {file}:{}: {message}\n", problem.line));
        }
        for hint in &found.hints {
            text.push_str(&format!("  {hint}\n"));
        }
        if !text.is_empty() {
            let text = format!("\nWhat to do:\n{text}\n");
            worker.send(Incoming::Output(text)).ok();
        }
        // They say the same about the same line, but better.
        let is_same = |a: &Problem, b: &Problem| a.file == b.file && a.line == b.line;
        problems.retain(|old| !found.problems.iter().any(|new| is_same(old, new)));
        problems.splice(0..0, found.problems);
    }

    fn run_hooks(
        &self,
        stage: &str,
        hooks: &Stage,
        worker: &SyncSender<Incoming>,
        stop: Option<&AtomicBool>,
        env: &Environment,
        problems: &mut Vec<Problem>,
    ) -> bool {
        let cancelled = || stop.is_some_and(|flag| flag.load(Ordering::Acquire));
        let mut success = true;
        for (index, hook) in hooks.programs().into_iter().enumerate() {
            if cancelled() {
                return false;
            }
            let Some((program, args)) = hook.args.split_first() else {
                return false;
            };
            worker
                .send(Incoming::Output(format!(
                    "{stage} {}: {program}\n",
                    index + 1
                )))
                .ok();
            let mut command = Command::new(program);
            command.args(args).env("BLINKWRIGHT_PROJECT", &self.folder);
            let (ok, output) = run(
                &hook.directory(&self.folder),
                command,
                self.compiler.as_deref(),
                env,
                worker,
                stop,
                Some(Instant::now() + Duration::from_secs(u64::from(hook.timeout_seconds))),
            );
            problems.extend(output.problems);
            if !ok {
                success = false;
                worker
                    .send(Incoming::Output(format!(
                        "{stage} {} failed. Check the program, working directory and arguments in Build settings.\n",
                        index + 1
                    )))
                    .ok();
                if hook.on_failure == FailurePolicy::Stop || cancelled() {
                    return false;
                }
            }
        }
        success && !cancelled()
    }
}

/// A program that has its own USB port brings it back a moment after its start.
fn wait_for_port(id: &str) {
    let end = Instant::now() + Duration::from_secs(5);
    let is_there = || serial::list().is_ok_and(|ports| ports.iter().any(|port| port.id == id));
    while !id.starts_with("socket://") && !is_there() && Instant::now() < end {
        thread::sleep(Duration::from_millis(100));
    }
}

/// STM32CubeMX2 1.2 leaves out a header of projects with TrustZone.
fn hint(problem: &Problem) -> Option<String> {
    let (file, _) = problem.message.split_once(": No such file")?;
    let file = file.rsplit(' ').next()?;
    let is_partition = file.starts_with("partition_stm32") && file.ends_with(".h");
    is_partition.then(|| {
        format!(
            "STM32CubeMX2 does not export {file}. Copy it from Include/Templates of the device \
             pack to generated/hal, and set there what is secure.\n"
        )
    })
}

/// What the framework of the project needs.
pub(crate) fn environment(
    folder: &Path,
    compiler: Option<&Path>,
    stop: Option<&AtomicBool>,
) -> io::Result<Environment> {
    let Some(lock) = tools::lock::read(folder)? else {
        return framework(folder, compiler, stop, &tools::lock::Resolved::default());
    };
    let pinned = project::lock::check(folder, &lock, compiler)?;
    let compiler = pinned.get(tools::Tool::Compiler).or(compiler);
    let mut environment = framework(folder, compiler, stop, &pinned)?;
    pinned.apply(&mut environment)?;
    Ok(environment)
}

fn framework(
    folder: &Path,
    compiler: Option<&Path>,
    stop: Option<&AtomicBool>,
    pinned: &tools::lock::Resolved,
) -> io::Result<Environment> {
    use tools::Tool;
    match project::system(folder) {
        System::Zephyr => {
            let mut zephyr = tools::zephyr(folder, compiler)?;
            if project::zephyr::board::needs_root(folder) {
                // In the form of CMake, which takes the slashes of Windows for signs.
                let root = folder.to_string_lossy().replace('\\', "/");
                zephyr.variables.push(("BOARD_ROOT".into(), root.into()));
            }
            if let Some(module) = project::zephyr::module_around(folder) {
                let module = module.to_string_lossy().replace('\\', "/");
                let name = "EXTRA_ZEPHYR_MODULES";
                zephyr.variables.push((name.into(), module.into()));
            }
            Ok(zephyr)
        }
        System::EspIdf => match pinned.get(Tool::EspIdf) {
            Some(file) => {
                let matches = |idf: &tools::EspIdf| idf.folder.join("tools/idf.py") == file;
                let idf = tools::esp_idfs()
                    .into_iter()
                    .chain(tools::esp_idf())
                    .find(matches)
                    .ok_or_else(|| io::Error::other("Restore the locked ESP-IDF and its tools."))?;
                idf.environment(|command| crate::discovery::query(command, stop))
            }
            None => match tools::esp_idf() {
                Some(idf) => idf.environment(|command| crate::discovery::query(command, stop)),
                None => Err(io::Error::other(
                    "ESP-IDF was not found. Install it in Settings → Packages or with \
                 `blinkwright install esp-idf`",
                )),
            },
        },
        System::Pico if let Some(sdk) = pinned.get(Tool::PicoSdk).and_then(Path::parent) => {
            Ok(tools::pico_with_tools(
                sdk.to_owned(),
                pinned.get(Tool::PicoTools).map(Path::to_owned),
            ))
        }
        System::Pico => match tools::pico_sdk() {
            Some(sdk) => Ok(tools::pico(sdk)),
            None if brings_sdk(folder) => Ok(Environment::default()),
            None => Err(tools::missing_pico_sdk()),
        },
        System::Other => Ok(Environment::default()),
    }
}

/// CMake keeps the paths of the version of Zephyr that built last. Another one
/// must begin again, for the same board. So must a bootloader that does not
/// know its overlay yet, or it would keep its old partitions.
pub(crate) fn for_this_zephyr(folder: &Path, command: String) -> String {
    let cache = std::fs::read_to_string(tools::output_folder(folder).join("CMakeCache.txt"))
        .unwrap_or_default();
    let entry = |name: &str| {
        let mut lines = cache.lines().filter_map(|line| line.split_once('='));
        let is_it = |key: &str| key.split_once(':').is_some_and(|(key, _)| key == name);
        lines.find_map(|(key, value)| is_it(key).then(|| value.to_owned()))
    };
    let real = |path: &Path| dunce::canonicalize(path).ok();
    let used = entry("ZEPHYR_BASE").and_then(|used| real(Path::new(&used)));
    let now = tools::zephyr_workspace(folder).and_then(|now| real(&now.join("zephyr")));
    let is_other = entry("ZEPHYR_BASE").is_some() && now.is_some() && used != now;
    let is_other = is_other || has_other_compiler(folder) || is_sysbuild_newer(folder);
    if !is_other && !crate::devicetree::bootloader_lacks_overlay(folder) {
        return command;
    }
    let is_plain = |board: &String| {
        let known = |c: char| c.is_ascii_alphanumeric() || "_-./@".contains(c);
        !board.is_empty() && !board.starts_with('-') && board.chars().all(known)
    };
    let Some(rest) = command.strip_prefix("west build") else {
        return command;
    };
    let has = |names: [&str; 2]| rest.split_whitespace().any(|word| names.contains(&word));
    if let Some(rest) = rest.strip_prefix(" -p auto") {
        return format!("west build -p always{rest}");
    }
    match entry("CACHED_BOARD").filter(is_plain) {
        _ if has(["-p", "--pristine"]) => command,
        _ if has(["-b", "--board"]) => format!("west build -p always{rest}"),
        Some(board) => format!("west build -p always -b {board}{rest}"),
        None => command,
    }
}

/// Sysbuild gives the programs their settings only once, so a change of this
/// file, such as another snippet, would do nothing without a word.
fn is_sysbuild_newer(folder: &Path) -> bool {
    let time = |path: PathBuf| path.metadata().and_then(|data| data.modified()).ok();
    let changed = time(folder.join("sysbuild.cmake"));
    let built = time(tools::output_folder(folder).join("CMakeCache.txt"));
    changed
        .zip(built)
        .is_some_and(|(changed, built)| changed > built)
}

/// CMake keeps the first compiler for ever. With several programs, each has a
/// folder and a cache of its own.
fn has_other_compiler(folder: &Path) -> bool {
    const NAME: &str = "ZEPHYR_TOOLCHAIN_VARIANT";
    let build = tools::output_folder(folder);
    let images = std::fs::read_dir(&build).into_iter().flatten().flatten();
    let folders = images.map(|image| image.path()).chain([build]);
    let before: Vec<_> = folders
        .filter_map(|image| {
            let cache = std::fs::read_to_string(image.join("CMakeCache.txt")).ok()?;
            let mut lines = cache.lines().filter(|line| line.starts_with(NAME));
            let value = lines.find_map(|line| line.split_once('='))?.1;
            (!value.is_empty()).then(|| value.to_owned())
        })
        .collect();
    let now = tools::zephyr(folder, None).ok().and_then(|environment| {
        let mut all = environment.variables.into_iter();
        all.find_map(|(name, value)| (name == NAME).then_some(value))
    });
    now.is_some_and(|now| before.iter().any(|name| *name != now.to_string_lossy()))
}

/// Whether the project says itself where the SDK of the Pico is.
fn brings_sdk(folder: &Path) -> bool {
    let text = std::fs::read_to_string(folder.join("CMakeLists.txt")).unwrap_or_default();
    text.contains("PICO_SDK_FETCH_FROM_GIT") || text.contains("set(PICO_SDK_PATH")
}

/// The system looks in the search path of Blinkwright, not in that of a new
/// command.
pub(crate) fn west(environment: &Environment) -> PathBuf {
    let name = format!("west{}", std::env::consts::EXE_SUFFIX);
    let mut own = environment.folders.iter().map(|folder| folder.join(&name));
    let program = own.find(|path| path.is_file());
    program.unwrap_or_else(|| name.into())
}

/// Asks the framework for its boards.
pub(crate) fn boards(folder: &Path, compiler: Option<&Path>) -> Result<Vec<BoardEntry>> {
    if project::system(folder) == System::Pico {
        let sdk = tools::pico_sdk().ok_or_else(tools::missing_pico_sdk)?;
        let boards = tools::pico_boards(&sdk)
            .into_iter()
            .filter(tools::PicoBoard::is_real)
            .map(|board| BoardEntry {
                id: board.id,
                name: board.chip.split('_').next().unwrap_or_default().into(),
                manufacturer: tools::maker_of(board.chip).unwrap_or("Other").into(),
                family: tools::family(board.chip),
            });
        return Ok(boards.collect());
    }
    let environment = tools::zephyr(folder, compiler)?;
    let program = west(&environment);
    let workspace = tools::zephyr_workspace(folder);
    let ask = |with_own: bool| {
        let mut west = Command::new(&program);
        environment.apply(&mut west, tools::search_path_for_builds(compiler));
        if let Some(workspace) = &workspace {
            west.current_dir(workspace);
        }
        west.args(["boards", "-f", "{name}|{full_name}|{qualifiers}"]);
        if with_own {
            west.arg("--board-root").arg(folder);
        }
        crate::discovery::query(&mut west, None)
    };
    let has_own = !project::zephyr::board::own(folder).is_empty();
    let mut output = ask(has_own)?;
    // One bad board of the project must not hide all of Zephyr.
    let is_bad = has_own && !output.status.success();
    if is_bad {
        output = ask(false)?;
    }
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return error(format!("west: {}", why.trim()));
    }
    let mut boards = read_boards(&String::from_utf8_lossy(&output.stdout))?;
    if let Some(workspace) = workspace {
        let mut described = tools::zephyr_boards(&workspace);
        let own = tools::own_boards(folder, &workspace);
        if is_bad {
            // The build tells what is wrong with it.
            boards.extend(own.iter().map(|board| BoardEntry {
                id: board.id.clone(),
                name: board.name.clone(),
                manufacturer: String::new(),
                family: String::new(),
            }));
        }
        described.extend(own);
        add_makers(&mut boards, &described);
    }
    Ok(boards)
}

/// West does not tell who makes the chip of a board.
fn add_makers(boards: &mut [BoardEntry], described: &[tools::ZephyrBoard]) {
    let short = |id: &str| id.split(['/', '@']).next().unwrap_or_default().to_owned();
    let known: HashMap<_, _> = described.iter().map(|one| (short(&one.id), one)).collect();
    for board in boards {
        let one = known.get(&short(&board.id));
        board.manufacturer = one.map_or("Other", |one| &one.manufacturer).into();
        board.family = one.map_or(String::new(), |one| one.family.clone());
    }
}

/// A board with several chips or cores has several names.
fn read_boards(text: &str) -> Result<Vec<BoardEntry>> {
    let mut budget = 4 * 1024 * 1024usize;
    let mut boards = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('|');
        let (Some(id), Some(name), Some(variants)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let variants = variants.split(',').filter(|v| !v.is_empty());
        let name = name.trim();
        let mut add = |id: String| -> Result<()> {
            // A long board name can be repeated for thousands of qualifiers.
            let bytes = id.len() + name.len();
            if boards.len() >= 32768 || bytes > budget {
                return error("Zephyr board list is too large. Check the output of west boards.");
            }
            budget -= bytes;
            boards.push(BoardEntry {
                id,
                name: name.to_owned(),
                manufacturer: String::new(),
                family: String::new(),
            });
            Ok(())
        };
        if variants.clone().nth(1).is_none() {
            add(id.to_owned())?;
        } else {
            for variant in variants {
                add(format!("{id}/{variant}"))?;
            }
        }
    }
    boards.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(boards)
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    use std::os::windows::process::CommandExt as _;
    let mut shell = Command::new("cmd");
    // With /S, `cmd` removes the outer quotes and changes nothing between them.
    // The standard library would write `\"` for quotes, which `cmd` keeps.
    shell.args(["/S", "/C"]);
    shell.raw_arg(format!("\"{command}\""));
    shell
}

#[cfg(not(windows))]
fn shell(command: &str) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", command]);
    shell
}

pub(crate) fn run(
    folder: &Path,
    mut shell: Command,
    compiler: Option<&Path>,
    environment: &Environment,
    worker: &SyncSender<Incoming>,
    stop: Option<&AtomicBool>,
    deadline: Option<Instant>,
) -> (bool, Output) {
    if stop.is_some_and(|s| s.load(Ordering::Acquire)) {
        return (false, Output::default());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        shell.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    if stop.is_some() {
        use std::os::unix::process::CommandExt as _;
        shell.process_group(0);
    }
    environment.apply(&mut shell, tools::search_path_for_builds(compiler));
    let child = shell
        .current_dir(folder)
        // Messages in English can be understood below.
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            let text = format!("cannot start the build: {error}\n");
            worker.send(Incoming::Output(text)).ok();
            return (false, Output::default());
        }
    };
    let output = child.stdout.take().expect("piped");
    let errors = child.stderr.take().expect("piped");
    #[cfg(unix)]
    let (output, errors) = (
        BuildPipe(output, stop, deadline),
        BuildPipe(errors, stop, deadline),
    );
    thread::scope(|scope| {
        let out = scope.spawn(|| follow(folder, output, worker));
        let err = scope.spawn(|| follow(folder, errors, worker));
        let mut interrupted = false;
        if let Some(stop) = stop {
            // Keep the leader unreaped while a descendant still holds a pipe.
            // Its process group ID cannot be reused until we finish signalling.
            loop {
                let expired = deadline.is_some_and(|end| Instant::now() >= end);
                if stop.load(Ordering::Acquire) || expired {
                    interrupted = true;
                    if expired {
                        worker
                            .send(Incoming::Output(
                                "Build hook timed out. Check for blocked tools.\n".into(),
                            ))
                            .ok();
                    }
                    if let Err(error) = stop_tree(&mut child) {
                        child.kill().ok();
                        worker.send(Incoming::Output(format!("Could not stop the build tree ({error}). Check for running tools.\n"))).ok();
                    }
                    break;
                }
                if out.is_finished() && err.is_finished() && !matches!(child.try_wait(), Ok(None)) {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        let success = child.wait().is_ok_and(|status| status.success()) && !interrupted;
        let mut output = out.join().unwrap_or_default();
        let errors = err.join().unwrap_or_default();
        output.problems.extend(errors.problems);
        output.text.push('\n');
        output.text.push_str(&errors.text);
        (success, output)
    })
}

// A tool can leave the build process group and retain its output pipes.
// Poll before each read so cancellation can end both readers without EOF.
#[cfg(unix)]
struct BuildPipe<'a, R>(R, Option<&'a AtomicBool>, Option<Instant>);

#[cfg(unix)]
impl<R: Read + std::os::fd::AsFd> Read for BuildPipe<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let Some(stop) = self.1 else {
            return self.0.read(buf);
        };
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        while !stop.load(Ordering::Acquire) && self.2.is_none_or(|end| Instant::now() < end) {
            let mut pipe = [PollFd::new(&self.0, PollFlags::IN)];
            match poll(&mut pipe, Some(&timeout)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                Ok(_) => return self.0.read(buf),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(0)
    }
}

#[cfg(unix)]
pub(super) fn stop_tree(child: &mut Child) -> io::Result<()> {
    use rustix::process::{Pid, Signal, getsid, kill_process, kill_process_group};
    let leader = Pid::from_child(child);
    // Ninja gives each of its commands a group of its own. While all stands
    // still, it starts no other. What went to another session wants to stay.
    kill_process_group(leader, Signal::STOP).ok();
    let session = getsid(Some(leader)).ok();
    let below = tools::process_family(child.id()).into_iter();
    let below = below.filter_map(|id| Pid::from_raw(i32::try_from(id).ok()?));
    let below = below.filter(|id| session.is_some() && getsid(Some(*id)).ok() == session);
    let below: Vec<_> = below.collect();
    let stopped = kill_process_group(leader, Signal::KILL);
    for process in below {
        kill_process(process, Signal::KILL).ok();
    }
    match stopped {
        Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(windows)]
pub(super) fn stop_tree(child: &mut Child) -> io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    let root =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("missing SystemRoot"))?;
    let status = Command::new(PathBuf::from(root).join("System32/taskkill.exe"))
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() || child.try_wait()?.is_some() {
        Ok(())
    } else {
        Err(io::Error::other(format!("taskkill failed with {status}")))
    }
}

const LINE_BYTES: usize = 64 * 1024;
const MAX_PROBLEMS: usize = 2048;
const PROBLEM_BYTES: usize = 2 * 1024 * 1024;
const TEXT_BYTES: usize = 1024 * 1024;

/// What a command wrote.
#[derive(Default)]
pub(crate) struct Output {
    problems: Vec<Problem>,
    pub text: String,
}

/// Lines without the commands of the compiler, and only the end if it is long.
#[derive(Default)]
struct Text(String);

impl Text {
    fn keep(&mut self, line: &str) {
        const LONGEST: usize = 2000;
        if line.len() > LONGEST || line.starts_with('[') {
            return;
        }
        if self.0.len() + line.len() > TEXT_BYTES {
            let half = self.0.len() / 2;
            let ends = self.0.match_indices('\n').map(|(index, _)| index);
            let end = ends.filter(|end| *end >= half).min();
            self.0.drain(..end.map_or(0, |end| end + 1));
        }
        self.0.push_str(line);
    }
}

fn follow(folder: &Path, stream: impl Read, worker: &SyncSender<Incoming>) -> Output {
    let (mut problems, mut kept) = (Vec::new(), Text::default());
    let mut budget = Some(PROBLEM_BYTES);
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = reader
            .by_ref()
            .take(LINE_BYTES as u64 + 1)
            .read_until(b'\n', &mut line);
        if !matches!(size, Ok(1..)) {
            break;
        }
        let long = line.len() > LINE_BYTES && !line.ends_with(b"\n");
        if long {
            line.truncate(LINE_BYTES);
            line.extend_from_slice(b" [rest of line omitted]\n");
        }
        let text = String::from_utf8_lossy(&line).into_owned();
        if let Some(remaining) = budget
            && let Some(problem) = problem(folder, text.trim_end())
            && !problems.contains(&problem)
        {
            let bytes = problem.message.len() + problem.file.as_os_str().len();
            if problems.len() >= MAX_PROBLEMS || bytes > remaining {
                budget = None;
                let warning =
                    "Diagnostic limit reached. Check the build output for further messages.\n";
                worker.send(Incoming::Output(warning.into())).ok();
            } else {
                budget = Some(remaining - bytes);
                problems.push(problem);
            }
        }
        kept.keep(&text);
        if worker.send(Incoming::Output(text)).is_err() {
            break;
        }
        if long && reader.skip_until(b'\n').is_err() {
            break;
        }
    }
    Output {
        problems,
        text: kept.0,
    }
}

/// Reads `src/main.c:12:5: error: 'x' undeclared`, as GCC and Clang write it.
fn problem(folder: &Path, line: &str) -> Option<Problem> {
    let (place, error, message) = [
        (": fatal error: ", true),
        (": error: ", true),
        (": warning: ", false),
    ]
    .into_iter()
    .find_map(|(mark, error)| {
        let (place, message) = line.split_once(mark)?;
        Some((place, error, message))
    })?;
    let mut numbers = place.rsplitn(3, ':');
    let last = numbers.next()?.parse().ok()?;
    // The linker gives only a line.
    let (line, column, file) = match numbers.next()?.parse() {
        Ok(line) => (line, last, numbers.next()?),
        Err(_) => (last, 1, place.rsplit_once(':')?.0),
    };
    Some(Problem {
        error,
        // Ninja and Make run in the build folder, but CMake gives whole paths.
        file: folder.join(file),
        line,
        column,
        message: message.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn explains_the_missing_header_of_trustzone() {
        let problem = |message: &str| api::Problem {
            error: true,
            file: "generated/hal/partition_stm32g5xx.h".into(),
            line: 55,
            column: 10,
            message: message.into(),
        };
        let missing = "fatal error: partition_stm32g564xx.h: No such file or directory";
        assert!(super::hint(&problem(missing)).is_some_and(|hint| hint.contains("g564xx.h")));
        assert!(super::hint(&problem("main.h: No such file or directory")).is_none());
    }

    /// `picotool load "build\my program.elf"` found no file.
    #[cfg(windows)]
    #[test]
    fn the_shell_of_windows_gets_quotes_as_they_are() {
        let output = shell(r#"echo "a b" && echo "c""#).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<_> = text.lines().map(str::trim).collect();
        assert_eq!(lines, [r#""a b""#, r#""c""#]);
    }

    #[test]
    fn another_version_of_zephyr_builds_from_the_beginning() {
        let name = format!("blinkwright-other-zephyr-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let app = root.join("app");
        for (path, text) in [
            (".west/config", ""),
            (
                "zephyr/VERSION",
                "VERSION_MAJOR = 3\nVERSION_MINOR = 7\nPATCHLEVEL = 0\n",
            ),
            ("app/build/CMakeCache.txt", ""),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let with = |base: &str, command: &str| {
            let cache = format!("ZEPHYR_BASE:PATH={base}\nCACHED_BOARD:STRING=a/nrf52810\n");
            std::fs::write(app.join("build/CMakeCache.txt"), cache).unwrap();
            for_this_zephyr(&app, command.into())
        };
        let same = root.join("zephyr").display().to_string();
        assert_eq!(with(&same, "west build"), "west build");
        assert_eq!(
            with(&same, "west build -p auto -b x"),
            "west build -p auto -b x"
        );
        assert_eq!(
            with("/gone", "west build"),
            "west build -p always -b a/nrf52810"
        );
        assert_eq!(
            with("/gone", "west build -p auto -b x"),
            "west build -p always -b x"
        );
        assert_eq!(
            with("/gone", "west build -b x --sysbuild"),
            "west build -p always -b x --sysbuild"
        );
        assert_eq!(with("/gone", "make"), "make");

        // A bootloader that was built before it had an overlay.
        let command = "west build --sysbuild";
        assert_eq!(with(&same, command), command);
        for (path, text) in [
            ("sysbuild/mcuboot.overlay", ""),
            (
                "build/mcuboot/CMakeCache.txt",
                "DTC_OVERLAY_FILE:STRING=/m/boot/zephyr/app.overlay\n",
            ),
        ] {
            let path = app.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let anew = "west build -p always -b a/nrf52810 --sysbuild";
        assert_eq!(with(&same, command), anew);
        let own = app.join("sysbuild/mcuboot.overlay").display().to_string();
        let cache = format!("DTC_OVERLAY_FILE:STRING={own}\n");
        std::fs::write(app.join("build/mcuboot/CMakeCache.txt"), cache).unwrap();
        assert_eq!(with(&same, command), command);

        // Settings for its programs that changed since.
        let sysbuild = app.join("sysbuild.cmake");
        let file = std::fs::File::create(&sysbuild).unwrap();
        let day = std::time::Duration::from_secs(86_400);
        let now = std::time::SystemTime::now();
        file.set_modified(now + day).unwrap();
        assert_eq!(with(&same, command), anew);
        file.set_modified(now - day).unwrap();
        assert_eq!(with(&same, command), command);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn hooks_are_ordered_and_failure_stops_the_build() {
        let folder = std::env::temp_dir().join(format!("blinkwright-hooks-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let mut job = Job {
            folder: folder.clone(),
            command: "echo build >> order".into(),
            compiler: None,
            client: 1,
            id: 1,
        };
        let (worker, _events) = std::sync::mpsc::sync_channel(64);
        let shell = match cfg!(windows) {
            true => ["C:\\Windows\\System32\\cmd.exe", "/C"],
            false => ["/bin/sh", "-c"],
        };
        let hook = |s: &str| Stage::Single([shell[0], shell[1], s].map(str::to_owned).into());
        let mut hooks = settings::hooks::Hooks {
            before: hook("echo before >> order"),
            after: hook("echo after >> order"),
        };
        let build = |job: &Job, hooks: &settings::hooks::Hooks| {
            job.stages(
                &worker,
                Some(&AtomicBool::new(false)),
                &Environment::default(),
                hooks,
            )
            .success
        };
        assert!(build(&job, &hooks));
        hooks.after = hook("exit 4");
        assert!(!build(&job, &hooks));
        job.command = "exit 5".into();
        hooks.after = hook("echo unexpected >> order");
        assert!(!build(&job, &hooks));
        hooks.before = hook("exit 1");
        job.command = "echo unexpected >> order".into();
        assert!(!build(&job, &hooks));
        // The shell of Windows also writes the space before `>>`.
        let order = std::fs::read_to_string(folder.join("order")).unwrap();
        let order: Vec<_> = order.split_whitespace().collect();
        assert_eq!(
            order,
            ["before", "build", "after", "before", "build", "before"]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ordered_hooks_use_working_directories_and_never_hide_failure() {
        use settings::hooks::Program;
        let folder =
            std::env::temp_dir().join(format!("blinkwright-ordered-hooks-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub dir")).unwrap();
        std::fs::write(folder.join("sub dir/marker"), "").unwrap();
        let job = Job {
            folder: folder.clone(),
            command: "echo build >> order".into(),
            compiler: None,
            client: 1,
            id: 1,
        };
        let (worker, _events) = std::sync::mpsc::sync_channel(64);
        let hook =
            |command: &str| Program::new(vec!["/bin/sh".into(), "-c".into(), command.into()]);
        let mut second = hook(r#"test -f marker && echo second >> "$BLINKWRIGHT_PROJECT/order""#);
        second.cwd = Some("sub dir".into());
        let mut hooks = settings::hooks::Hooks {
            before: Stage::Ordered(vec![hook("echo first >> order"), second]),
            after: Stage::Ordered(vec![hook("echo last >> order")]),
        };
        let build = |hooks: &settings::hooks::Hooks| {
            job.stages(
                &worker,
                Some(&AtomicBool::new(false)),
                &Environment::default(),
                hooks,
            )
            .success
        };
        assert!(build(&hooks));
        let mut fail = hook("exit 7");
        fail.on_failure = FailurePolicy::ContinueStage;
        hooks.before = Stage::Ordered(vec![fail.clone(), hook("echo continued >> order")]);
        assert!(!build(&hooks));
        hooks.before = Stage::default();
        hooks.after = Stage::Ordered(vec![fail, hook("echo reported >> order")]);
        assert!(!build(&hooks));
        assert_eq!(
            std::fs::read_to_string(folder.join("order")).unwrap(),
            "first\nsecond\nbuild\nlast\ncontinued\nbuild\nreported\n"
        );
        let mut timed = hook("sleep 10");
        timed.timeout_seconds = 1;
        hooks.before = Stage::Ordered(vec![timed, hook("echo unexpected >> order")]);
        let start = Instant::now();
        assert!(!build(&hooks));
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(
            !std::fs::read_to_string(folder.join("order"))
                .unwrap()
                .contains("unexpected")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn hook_deadline_stops_the_process_group() {
        let (worker, events) = std::sync::mpsc::sync_channel(10);
        let start = Instant::now();
        let (ok, _) = run(
            Path::new("."),
            shell("sleep 10"),
            None,
            &Environment::default(),
            &worker,
            Some(&AtomicBool::new(false)),
            Some(start + Duration::from_millis(100)),
        );
        assert!(!ok && start.elapsed() < Duration::from_secs(5));
        assert!(
            events
                .try_iter()
                .any(|e| matches!(e,Incoming::Output(line) if line.contains("timed out")))
        );
    }

    #[test]
    fn oversized_line_cannot_hide_the_next_diagnostic() {
        let (sender, events) = std::sync::mpsc::sync_channel(3);
        let text = format!(
            "{}\nsrc/main.c:7:2: error: missing\n",
            "x".repeat(LINE_BYTES * 8)
        );
        let problems = follow(Path::new("."), text.as_bytes(), &sender).problems;
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 7);
        let Incoming::Output(first) = events.try_recv().unwrap() else {
            panic!()
        };
        assert!(first.contains("omitted") && first.len() < LINE_BYTES + 100);
    }

    #[test]
    fn caps_diagnostics_but_keeps_forwarding_output() {
        let (sender, events) = std::sync::mpsc::sync_channel(MAX_PROBLEMS + 10);
        let text: String = (1..=MAX_PROBLEMS + 3)
            .map(|i| format!("main.c:{i}:2: error: missing\n"))
            .collect();
        let problems = follow(Path::new("."), text.as_bytes(), &sender).problems;
        assert_eq!(problems.len(), MAX_PROBLEMS);
        let output: Vec<_> = events.try_iter().collect();
        assert_eq!(output.len(), MAX_PROBLEMS + 4);
        assert!(
            matches!(output.last(), Some(Incoming::Output(text)) if text.ends_with("missing\n"))
        );
    }

    #[test]
    fn rejects_excessive_board_name_expansion() {
        let line = format!("board|{}|{}", "a".repeat(8192), "cpu,".repeat(1024));
        assert!(read_boards(&line).is_err());
    }

    #[test]
    fn lists_boards_with_their_variants() {
        let text = "bbc_microbit|micro:bit|nrf51822\n\
                    nrf5340dk|nRF5340 DK|nrf5340/cpuapp,nrf5340/cpunet\n";
        let boards = read_boards(text).unwrap();
        let ids: Vec<_> = boards.iter().map(|board| board.id.as_str()).collect();
        let dk = ["nrf5340dk/nrf5340/cpuapp", "nrf5340dk/nrf5340/cpunet"];
        assert_eq!(ids, ["bbc_microbit", dk[0], dk[1]]);
        assert_eq!(boards[0].name, "micro:bit");
    }

    #[test]
    fn understands_the_compiler() {
        let read = |line: &str| problem(Path::new("/p"), line);
        let found = read("/p/src/main.c:12:5: error: 'x' undeclared").unwrap();
        assert_eq!(found.file, Path::new("/p/src/main.c"));
        assert_eq!((found.line, found.column, found.error), (12, 5, true));
        assert_eq!(found.message, "'x' undeclared");
        let found = read("src/a.c:3:1: warning: unused variable").unwrap();
        assert_eq!(found.file, Path::new("/p/src/a.c"));
        assert!(!found.error);
        assert_eq!(read("[3/7] Building C object main.c.obj"), None);
        assert_eq!(read("ninja: error: loading 'build.ninja'"), None);
    }
}
