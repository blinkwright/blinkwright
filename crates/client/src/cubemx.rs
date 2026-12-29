//! Lets STM32CubeMX create a project or generate its code again, without its
//! window. STM32CubeMX2 is different, see `cubemx2`.

use std::{
    collections::BTreeMap,
    env, fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use project::{CubeChip, CubeTool};
use serde::Serialize;
use tools::Tool;

use crate::{Follower, Part, cubemx2};

/// Enough for a slow computer. CubeMX can also wait for ever, for example for
/// a package that it does not have.
const TIME_LIMIT: Duration = Duration::from_secs(180);
const CHECK: Duration = Duration::from_millis(50);
/// Built files, and what Git keeps for itself.
/// Whether it can be asked line by line. ST describes it for all systems, but it
/// was only tried on a Mac. The others start CubeMX twice, which always worked.
const ANSWERS_AT_ONCE: bool = cfg!(target_os = "macos");
const SKIPPED: [&str; 3] = [".git", "build", "Debug"];
const MISSING: &str = "STM32CubeMX was not found. Install it from \
    https://www.st.com/en/development-tools/stm32cubemx.html, or set STM32CubeMX_PATH to its folder.";

/// ST has neither of its two programs for Linux on Arm.
const NOT_HERE: &str = "STM32CubeMX is not available for Linux on Arm. Generate the code on \
    another computer, with the toolchain CMake, and open its folder here.";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Generated {
    /// The project of CubeMX.
    pub file: String,
    pub seconds: f32,
    /// New, changed and removed files, relative to the folder.
    pub changed: Vec<String>,
    /// Generated files that the user has changed. They are older than the rest.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
}

/// A project that was just created.
#[derive(Clone, Debug, Serialize)]
pub struct Created {
    /// All of it, for version control.
    pub folder: PathBuf,
    /// The part of it that Blinkwright opens.
    pub project: PathBuf,
    /// Why there is no code yet, and what to do.
    pub note: Option<String>,
}

pub(crate) fn program() -> Result<PathBuf, String> {
    tools::cube_mx().ok_or_else(|| missing(Tool::CubeMx, MISSING))
}

pub(crate) fn missing(tool: Tool, how_to_get_it: &str) -> String {
    match tool.is_for_this_system() {
        true => how_to_get_it.to_owned(),
        false => NOT_HERE.to_owned(),
    }
}

/// Whether the program for such a file is there. Looking for it needs no time.
pub fn find_program(is_second: bool) -> Result<PathBuf, String> {
    match is_second {
        true => cubemx2::program(),
        false => program(),
    }
}

/// Creates the folder `name` with a project for this chip.
pub fn create(
    parent: &Path,
    name: &str,
    chip: &CubeChip,
    follower: &dyn Follower,
) -> Result<Created, String> {
    project::validate_name(name)?;
    if chip.asks {
        return Err(format!(
            "STM32CubeMX asks something about the {} in its window. Create the \
             project there with the toolchain CMake, then open its folder.",
            chip.name()
        ));
    }
    let parent = dunce::canonicalize(parent)
        .map_err(|error| format!("Choose an existing project location: {error}"))?;
    let folder = parent.join(name);
    if folder.exists() {
        return Err("This folder already exists. Choose a different name or location.".into());
    }
    let program = find_program(chip.tool == CubeTool::CubeMx2)?;
    fs::create_dir(&folder)
        .map_err(|error| format!("Cannot create the folder. {}", storage::explain(&error)))?;
    let created = match chip.tool {
        CubeTool::CubeMx => create_first(&program, &folder, name, chip, follower),
        CubeTool::CubeMx2 => cubemx2::create(program, &folder, name, chip, follower),
    };
    if created.is_err() {
        // Nobody else has written into it.
        fs::remove_dir_all(&folder).ok();
    }
    created
}

/// First only the `.ioc` file, because it names the package. Without that one,
/// CubeMX would begin to download it, and then wait for ever.
fn create_first(
    program: &Path,
    folder: &Path,
    name: &str,
    chip: &CubeChip,
    follower: &dyn Follower,
) -> Result<Created, String> {
    let file = folder.join(format!("{name}.ioc"));
    let parent = quoted(folder.parent().unwrap_or(folder))?;
    let copy = folder.join("board-of-st.ioc");
    let load = match chip.board.as_str() {
        "" => format!("load {}", chip.reference),
        // `loadboard` does the same, but never returns for some boards.
        _ => {
            fs::copy(&chip.board_file, &copy)
                .map_err(|error| format!("Cannot read ST's file for {}: {error}", chip.board))?;
            format!("config load {}", quoted(&copy)?)
        }
    };
    let commands = format!(
        "{load}\nproject name {name}\nproject toolchain CMake\nproject path {parent}\n\
         config saveas {}\n",
        quoted(&file)?
    );
    let missing = |output: &str| {
        let settings = fs::read_to_string(&file).map_err(|_| {
            let why = complaint(output);
            format!(
                "STM32CubeMX could not create a project for {}.{why}",
                chip.name()
            )
        })?;
        check_name(&file, &settings)?;
        // CubeMX writes the newest version that it knows, and accepts no other.
        let exact = settings.replace("ProjectManager.LastFirmware=true", "");
        Ok::<_, String>(check_package(&exact, &tools::cube_repository()).err())
    };
    follower.begins(Part::Chip);
    let note = if ANSWERS_AT_ONCE {
        let code = format!("config load {}\nproject generate\n", quoted(&file)?);
        let mut note = Ok(None);
        let output = converse(program, &commands, follower, &mut |output| {
            note = missing(output);
            let goes_on = matches!(note, Ok(None));
            if goes_on {
                follower.begins(Part::Code);
            }
            // Without reading it again, no code is written below a folder with a
            // space, and CubeMX still answers `OK`.
            goes_on.then(|| code.clone())
        })?;
        let note = note?;
        if note.is_none() {
            // The answers after those that created the project.
            let answers = answers(&output);
            if !matches!(answers.get(commands.lines().count()..), Some(["OK", "OK"])) {
                return Err(without_code(&output));
            }
            if !folder.join("CMakeLists.txt").is_file() {
                generate(folder, follower)?;
            }
        }
        note
    } else {
        let output = run(program, &format!("{commands}exit\n"), follower)?;
        let note = missing(&output)?;
        if note.is_none() {
            follower.begins(Part::Code);
            generate(folder, follower)?;
        }
        note
    };
    follower.begins(Part::Prepare);
    if copy.is_file() {
        // Only one file belongs to the project.
        fs::remove_file(&copy).map_err(|error| error.to_string())?;
    }
    project::cubemx::configure(folder, &chip.part)?;
    Ok(Created {
        folder: folder.to_owned(),
        project: folder.to_owned(),
        note: note.map(|why| format!("There is no code yet. {why} Then generate the code.")),
    })
}

/// Opens the project in the window of CubeMX.
pub fn open(folder: &Path) -> Result<String, String> {
    let info = inspect(folder)?;
    if is_second(&info.file) {
        return Err(format!("Open {} in STM32CubeMX2 itself.", info.file));
    }
    tools::open_with(&program()?, &folder.join(&info.file))
        .map_err(|error| format!("STM32CubeMX does not start: {error}"))?;
    Ok(info.file)
}

/// Whether it belongs to STM32CubeMX2.
pub fn is_second(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(".ioc2")
}

fn inspect(folder: &Path) -> Result<project::cubemx::CubeMx, String> {
    let info = project::cubemx::inspect(folder)?;
    let info = info.ok_or("Open the folder containing the CubeMX .ioc file.")?;
    if info.file.to_ascii_lowercase().ends_with(".ioc") || is_second(&info.file) {
        return Ok(info);
    }
    Err("The .ioc2 file is not beside this folder. Generate the project in STM32CubeMX2.".into())
}

pub fn generate(folder: &Path, follower: &dyn Follower) -> Result<Generated, String> {
    let info = inspect(folder)?;
    let folder = dunce::canonicalize(folder).map_err(|error| error.to_string())?;
    if is_second(&info.file) {
        return cubemx2::generate(&folder, info.file, follower);
    }
    let program = program()?;
    let file = folder.join(&info.file);
    let settings = fs::read(&file).map_err(|error| error.to_string())?;
    let settings = String::from_utf8_lossy(&settings);
    check_name(&file, &settings)?;
    check_package(&settings, &tools::cube_repository())?;
    let script = script(&file)?;
    let before = contents(&folder);
    let begin = Instant::now();
    let output = run(&program, &script, follower)?;
    judge(&output)?;
    let after = contents(&folder);
    Ok(Generated {
        file: info.file,
        seconds: begin.elapsed().as_secs_f32(),
        changed: differences(&before, &after),
        kept: Vec::new(),
    })
}

/// One of the lines `name=value` of a project.
fn value<'a>(settings: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = settings.lines().filter_map(|line| line.split_once('='));
    let (_, value) = lines.find(|(key, _)| *key == name)?;
    Some(value.trim())
}

/// Without the package, CubeMX would ask or download it.
fn check_package(settings: &str, repository: &Path) -> Result<(), String> {
    let own = value(settings, "ProjectManager.CustomerFirmwarePackage");
    let Some(package) = value(settings, "ProjectManager.FirmwarePackage") else {
        return Ok(());
    };
    if own.is_some_and(|folder| !folder.is_empty()) || package.is_empty() {
        return Ok(());
    }
    let folder = package.replace(' ', "_");
    let is_latest = value(settings, "ProjectManager.LastFirmware") == Some("true");
    let start = match folder.rsplit_once("_V") {
        Some((family, _)) if is_latest => format!("{family}_V"),
        _ => folder,
    };
    let mut all = fs::read_dir(repository).into_iter().flatten().flatten();
    let is_there = all.any(|entry| {
        let is_folder = entry.file_type().is_ok_and(|kind| !kind.is_file());
        let name = entry.file_name().to_string_lossy().into_owned();
        is_folder
            && if is_latest {
                name.starts_with(&start)
            } else {
                name == start
            }
    });
    if is_there {
        return Ok(());
    }
    Err(format!(
        "The project needs {package}, which is not installed. Install it in CubeMX under \
         Help → Manage embedded software packages."
    ))
}

/// CubeMX complains about such a name in a window, also when it was started
/// without one, and waits until somebody closes it.
fn check_name(file: &Path, settings: &str) -> Result<(), String> {
    let value = |name| value(settings, name);
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = value("ProjectManager.ProjectName").unwrap_or_default();
    let is_plain = |name: &str| {
        let mut all = name.chars();
        all.all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    };
    let is_cmake = value("ProjectManager.TargetToolchain") == Some("CMake");
    if is_cmake && !(is_plain(&stem) && is_plain(name)) {
        return Err(format!(
            "CubeMX generates CMake projects only if their name has no spaces and no special \
             characters except - and _. Save `{stem}` under another name in CubeMX."
        ));
    }
    Ok(())
}

/// CubeMX splits a path at its spaces, unless it is in quotes.
fn quoted(path: &Path) -> Result<String, String> {
    let path = path.display().to_string();
    if path.contains(['"', '\n', '\r']) {
        return Err("CubeMX cannot read a path with quotes. Rename the folder.".into());
    }
    Ok(format!("\"{path}\""))
}

fn script(file: &Path) -> Result<String, String> {
    let path = quoted(file)?;
    Ok(format!("config load {path}\nproject generate\nexit\n"))
}

/// CubeMX says `OK` or `KO` for each command. When it is asked line by line, the
/// milliseconds stand before it, as in `MX> 32 OK`.
fn answers(output: &str) -> Vec<&str> {
    let answer = |line| {
        let line = str::trim(line).trim_start_matches("MX> ").trim_start();
        let word = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let word = word.trim_start();
        ["OK", "KO"].contains(&word).then_some(word)
    };
    output.lines().filter_map(answer).collect()
}

/// It always ends without an error.
fn judge(output: &str) -> Result<(), String> {
    match answers(output).as_slice() {
        ["OK", "OK"] => return Ok(()),
        ["KO", ..] => return Err("CubeMX could not read the .ioc file. Open it in CubeMX.".into()),
        _ => {}
    }
    Err(without_code(output))
}

fn without_code(output: &str) -> String {
    format!(
        "CubeMX could not generate the code. Open the .ioc file in CubeMX, where it asks for \
         what is missing.{}",
        complaint(output)
    )
}

/// The last problem that CubeMX tells of.
fn complaint(output: &str) -> String {
    if output.contains("HeadlessException") {
        return " It needs a desktop, even without its window. Try again in a session with a screen."
            .into();
    }
    let mut lines = output.lines().rev();
    let why = lines.find(|line| line.contains("[ERROR") || line.contains("Exception"));
    why.map(|line| format!(" It said: {}", line.trim()))
        .unwrap_or_default()
}

/// Two that start at the same time disturb each other in the folder with their
/// settings, and then one waits for ever.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(program: &Path, script: &str, follower: &dyn Follower) -> Result<String, String> {
    let _alone = alone();
    let input = temporary("txt");
    fs::write(&input, script).map_err(|error| error.to_string())?;
    let mut command = without_launcher(program);
    // With a relative path, it waits for ever.
    command.arg("-q").arg(&input);
    let result = finish(command, follower);
    fs::remove_file(input).ok();
    result
}

/// Asks line by line. `next` sees the output after the answers to `commands`,
/// and tells what to do before the end. So CubeMX starts only once, which takes
/// far longer than all its work.
fn converse(
    program: &Path,
    commands: &str,
    follower: &dyn Follower,
    next: &mut dyn FnMut(&str) -> Option<String>,
) -> Result<String, String> {
    let _alone = alone();
    let mut command = without_launcher(program);
    command.arg("-i");
    let wanted = commands.lines().count();
    let mut has_begun = false;
    let mut is_asked = false;
    finish_with(command, follower, &mut |output| {
        if !has_begun {
            has_begun = true;
            return Some(commands.to_owned());
        }
        if is_asked || answers(output).len() < wanted {
            return None;
        }
        is_asked = true;
        Some(format!("{}exit\n", next(output).unwrap_or_default()))
    })
}

/// On Windows, the program only starts the Java beside it, as a program without
/// a console. That one waits for ever instead of reading the script, and nobody
/// gets its answers. So Java is started directly, in the way of ST's manual.
fn without_launcher(program: &Path) -> Command {
    let java = program.with_file_name(r"jre\bin\java.exe");
    if !cfg!(windows) || !java.is_file() {
        return tools::background(program);
    }
    let options = fs::read_to_string(program.with_extension("l4j.ini")).unwrap_or_default();
    let mut command = tools::background(java);
    command
        .args(options.split_whitespace())
        .arg("-jar")
        .arg(program);
    command
}

pub(crate) fn temporary(kind: &str) -> PathBuf {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("blinkwright-cubemx-{}-{number}.{kind}", std::process::id());
    env::temp_dir().join(name)
}

/// Runs it to its end, and returns what it wrote.
pub(crate) fn finish(command: Command, follower: &dyn Follower) -> Result<String, String> {
    finish_with(command, follower, &mut |_| None)
}

/// `types` sees what it wrote until now, and returns what to answer.
fn finish_with(
    mut command: Command,
    follower: &dyn Follower,
    types: &mut dyn FnMut(&str) -> Option<String>,
) -> Result<String, String> {
    let fails = |error: io::Error| format!("STM32CubeMX does not start: {error}");
    let first = types("");
    let input = match first {
        Some(_) => Stdio::piped(),
        None => Stdio::null(),
    };
    // It writes more than fits into a pipe.
    let log = Log::new().map_err(fails)?;
    let (output, errors) = log.ends().map_err(fails)?;
    tools::let_signals_through();
    let child = command.stdin(input).stdout(output).stderr(errors).spawn();
    let mut child = child.map_err(fails)?;
    let mut keys = child.stdin.take();
    let mut write = |text: String| {
        follower.says(&text);
        if let Some(keys) = &mut keys {
            // If it has ended, its output tells why.
            keys.write_all(text.as_bytes()).ok();
            keys.flush().ok();
        }
    };
    if let Some(text) = first {
        write(text);
    }
    let mut said = Said::new(log);
    let mut begin = Instant::now();
    loop {
        let has_ended = child.try_wait().map_err(fails)?.is_some();
        if said.read(has_ended, follower).map_err(fails)?
            && let Some(text) = types(&said.text)
        {
            write(text);
            begin = Instant::now();
        }
        if has_ended {
            return Ok(said.text);
        }
        let why = match begin.elapsed() > TIME_LIMIT {
            true => "CubeMX took more than three minutes. Open the project in CubeMX to see why.",
            false if follower.is_cancelled() => "Cancelled. Some files may have been written.",
            false => {
                thread::sleep(CHECK);
                continue;
            }
        };
        child.kill().ok();
        child.wait().ok();
        return Err(why.into());
    }
}

/// Where a program writes, which is gone afterwards.
struct Log(PathBuf);

impl Log {
    fn new() -> io::Result<Self> {
        let log = Self(temporary("log"));
        fs::File::create(&log.0)?;
        Ok(log)
    }

    /// For its messages and its errors, which stand below each other.
    fn ends(&self) -> io::Result<(fs::File, fs::File)> {
        let output = fs::File::options().append(true).open(&self.0)?;
        let errors = output.try_clone()?;
        Ok((output, errors))
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        fs::remove_file(&self.0).ok();
    }
}

/// What a program wrote until now.
struct Said {
    text: String,
    /// The begin of a line, which can end within a letter.
    rest: Vec<u8>,
    file: Option<fs::File>,
    log: Log,
}

impl Said {
    fn new(log: Log) -> Self {
        Self {
            text: String::new(),
            rest: Vec::new(),
            file: None,
            log,
        }
    }

    /// Whether there are new lines.
    fn read(&mut self, has_ended: bool, follower: &dyn Follower) -> io::Result<bool> {
        let file = match &mut self.file {
            Some(file) => file,
            None => self.file.insert(fs::File::open(&self.log.0)?),
        };
        file.read_to_end(&mut self.rest)?;
        let end = match has_ended {
            true => self.rest.len(),
            false => self
                .rest
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |at| at + 1),
        };
        if end == 0 {
            return Ok(false);
        }
        let lines: Vec<_> = self.rest.drain(..end).collect();
        let lines = String::from_utf8_lossy(&lines);
        follower.says(&lines);
        self.text.push_str(&lines);
        Ok(true)
    }
}

pub(crate) type Contents = BTreeMap<PathBuf, u64>;

/// CubeMX writes all files again, so only their content tells what changed.
pub(crate) fn contents(folder: &Path) -> Contents {
    let mut contents = Contents::new();
    let mut waiting = vec![folder.to_owned()];
    while let Some(next) = waiting.pop() {
        for entry in fs::read_dir(next).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && !SKIPPED.iter().any(|skipped| name == *skipped) {
                waiting.push(path);
            } else if kind.is_file()
                && let (Ok(bytes), Ok(inside)) = (fs::read(&path), path.strip_prefix(folder))
            {
                let mut hasher = DefaultHasher::new();
                bytes.hash(&mut hasher);
                contents.insert(inside.to_owned(), hasher.finish());
            }
        }
    }
    contents
}

pub(crate) fn differences(before: &Contents, after: &Contents) -> Vec<String> {
    let new = after
        .iter()
        .filter(|(path, hash)| before.get(*path) != Some(hash));
    let gone = before.iter().filter(|(path, _)| !after.contains_key(*path));
    let mut names: Vec<_> = new
        .chain(gone)
        .map(|(path, _)| path.display().to_string())
        .collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_that_cubemx_needs_a_desktop() {
        let output = "Exception in thread \"main\" java.awt.HeadlessException: \nNo X11 DISPLAY";
        assert!(complaint(output).contains("needs a desktop"));
        assert!(
            complaint("java.io.IOException: gone").ends_with("It said: java.io.IOException: gone")
        );
    }

    #[test]
    fn reads_the_answers_of_cubemx() {
        assert_eq!(judge("[INFO] a\nOK\n[INFO] b\nOK\nBye bye"), Ok(()));
        assert!(
            judge("KO\nKO\nBye bye")
                .unwrap_err()
                .contains("read the .ioc")
        );
        let failed = judge("OK\n[ERROR] no package\nKO\n").unwrap_err();
        assert!(failed.contains("no package"), "{failed}");
        assert!(judge("").is_err());
        let quoted = script(Path::new("/my projects/a.ioc")).unwrap();
        assert!(quoted.starts_with("config load \"/my projects/a.ioc\"\n"));
        assert!(script(Path::new("/a\"b.ioc")).is_err());
    }

    #[test]
    fn reads_the_answers_between_the_questions() {
        let output = "MX> 12738 OK\nMX> projectName main file===/a/OK.ioc\n40 OK\nMX> 7 KO\nMX>";
        assert_eq!(answers(output), ["OK", "OK", "KO"]);
        assert!(answers("BOOK\n[INFO] x:1 - 3 OK\n12\n").is_empty());
    }

    /// Keeps what it hears, and ends the program at a word.
    #[cfg(unix)]
    #[derive(Default)]
    struct Listener {
        heard: std::cell::RefCell<String>,
        until: &'static str,
    }

    #[cfg(unix)]
    impl Follower for Listener {
        fn is_cancelled(&self) -> bool {
            !self.until.is_empty() && self.heard.borrow().contains(self.until)
        }

        fn says(&self, text: &str) {
            self.heard.borrow_mut().push_str(text);
        }
    }

    #[cfg(unix)]
    fn shell(script: &str) -> Command {
        let mut command = tools::background("sh");
        command.args(["-c", script]);
        command
    }

    /// The program waits for each answer, as CubeMX does.
    #[cfg(unix)]
    #[test]
    fn answers_a_program_while_it_runs() {
        let script = "read a; echo \"got $a\"; echo '3 OK'; read b; printf \"then $b\"";
        let listener = Listener::default();
        let mut talk = ["one\n", "two\n"].into_iter();
        let output = finish_with(shell(script), &listener, &mut |output| {
            let is_time = output.is_empty() || !answers(output).is_empty();
            is_time.then(|| talk.next().map(str::to_owned)).flatten()
        });
        assert_eq!(output.unwrap(), "got one\n3 OK\nthen two");
        let heard = listener.heard.borrow();
        assert_eq!(*heard, "one\ngot one\n3 OK\ntwo\nthen two");
    }

    #[cfg(unix)]
    #[test]
    fn ends_a_program_when_nobody_wants_it() {
        let listener = Listener {
            until: "begins",
            ..Listener::default()
        };
        let begin = Instant::now();
        let why = finish(shell("echo it begins; exec sleep 60"), &listener).unwrap_err();
        assert!(why.starts_with("Cancelled"), "{why}");
        assert!(begin.elapsed() < Duration::from_secs(30));
    }

    #[cfg(windows)]
    #[test]
    fn starts_java_without_the_launcher() {
        let folder = temporary("java");
        let program = folder.join("STM32CubeMX.exe");
        let words = |program: &Path| {
            let command = without_launcher(program);
            let words = command.get_args().map(|word| word.to_os_string());
            (
                PathBuf::from(command.get_program()),
                words.collect::<Vec<_>>(),
            )
        };
        assert_eq!(words(&program), (program.clone(), Vec::new()));
        let java = folder.join(r"jre\bin\java.exe");
        fs::create_dir_all(java.parent().unwrap()).unwrap();
        fs::write(&java, "").unwrap();
        fs::write(
            folder.join("STM32CubeMX.l4j.ini"),
            "-Da=b\r\n--add-opens x/y=ALL\r\n",
        )
        .unwrap();
        let wanted = ["-Da=b", "--add-opens", "x/y=ALL", "-jar"].map(Into::into);
        let wanted = wanted.into_iter().chain([program.clone().into()]).collect();
        assert_eq!(words(&program), (java, wanted));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn refuses_a_name_that_opens_a_window_of_cubemx() {
        let check = |file: &str, toolchain: &str, name: &str| {
            let text = format!(
                "ProjectManager.ProjectName={name}\r\nProjectManager.TargetToolchain={toolchain}\r\n"
            );
            check_name(Path::new(file), &text)
        };
        assert_eq!(check("my-motor_2.ioc", "CMake", "my-motor_2"), Ok(()));
        assert_eq!(check("my motor.ioc", "EWARM", "my motor"), Ok(()));
        assert!(check("my motor.ioc", "CMake", "my motor").is_err());
        assert!(check("motor.ioc", "CMake", "my motor").is_err());
    }

    #[test]
    fn asks_for_a_missing_package() {
        let folder = env::temp_dir().join(format!("blinkwright-packs-{}", std::process::id()));
        fs::create_dir_all(folder.join("STM32Cube_FW_F4_V1.28.3")).unwrap();
        let check = |package: &str, latest: bool| {
            let text = format!(
                "ProjectManager.CustomerFirmwarePackage=\n\
                 ProjectManager.FirmwarePackage={package}\nProjectManager.LastFirmware={latest}\n"
            );
            check_package(&text, &folder)
        };
        assert_eq!(check("STM32Cube FW_F4 V1.28.3", false), Ok(()));
        assert_eq!(check("STM32Cube FW_F4 V1.25.0", true), Ok(()));
        let missing = check("STM32Cube FW_F4 V1.25.0", false).unwrap_err();
        assert!(missing.contains("needs STM32Cube FW_F4 V1.25.0"));
        assert!(check("STM32Cube FW_G0 V1.6.0", true).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn creates_nothing_beside_a_mistake() {
        let parent = env::temp_dir().join(format!("blinkwright-create-{}", std::process::id()));
        fs::create_dir_all(parent.join("old")).unwrap();
        let mut chip = CubeChip {
            board: String::new(),
            board_file: PathBuf::new(),
            part: "STM32H745ZI".into(),
            reference: "STM32H745ZITx".into(),
            package: "LQFP144".into(),
            core: "Cortex-M7 + Cortex-M4".into(),
            flash_kib: 2048,
            ram_kib: 1024,
            tool: CubeTool::CubeMx,
            asks: true,
        };
        let why = |name: &str, chip: &CubeChip| create(&parent, name, chip, &|| false).unwrap_err();
        assert!(why("new", &chip).contains("in its window"));
        chip.asks = false;
        assert!(why("old", &chip).contains("already exists"));
        assert!(why("a b", &chip).contains("portable name"));
        assert!(!parent.join("new").exists());
        fs::remove_dir_all(parent).unwrap();
    }

    /// `BLINKWRIGHT_CHIP=STM32F411RETx cargo test -p client creates_a_project -- --ignored`
    #[test]
    #[ignore = "needs STM32CubeMX or STM32CubeMX2 with the family of the chip"]
    fn creates_a_project_for_a_chip() {
        let chip = env::var("BLINKWRIGHT_CHIP").expect("BLINKWRIGHT_CHIP");
        let chip = project::cube_chip(&chip).unwrap();
        let parent = env::temp_dir().join(format!("blinkwright new {}", std::process::id()));
        fs::create_dir_all(&parent).unwrap();
        let created = create(&parent, "motor", &chip, &|| false).unwrap();
        assert_eq!(created.note, None);
        let info = project::cubemx::inspect(&created.project).unwrap().unwrap();
        assert!(info.configured && info.build_command.is_some());
        assert_eq!(info.chip, chip.part);

        // What the user writes stays, and nothing else changes.
        let names = ["Core/Src/main.c", "Src/main.c", "main.c"];
        let main = names.map(|name| created.project.join(name));
        let main = main.into_iter().find(|path| path.is_file()).unwrap();
        let text = fs::read_to_string(&main).unwrap();
        let mine = match text.contains("/* USER CODE BEGIN 2 */") {
            true => text.replacen(
                "/* USER CODE BEGIN 2 */",
                "/* USER CODE BEGIN 2 */\n  mine();",
                1,
            ),
            false => format!("{text}\n/* mine */\n"),
        };
        fs::write(&main, &mine).unwrap();
        let again = generate(&created.folder, &|| false).unwrap();
        assert_eq!(fs::read_to_string(&main).unwrap(), mine);
        let mut changed = again.changed;
        // Where CubeMX notes what it did last.
        changed.retain(|name| name != ".mxproject");
        assert!(changed.is_empty(), "{changed:?}");
        fs::remove_dir_all(parent).unwrap();
    }

    /// `BLINKWRIGHT_IOC=/folder/with/ioc cargo test -p client cubemx -- --ignored`
    #[test]
    #[ignore = "needs STM32CubeMX, and changes the project that the variable names"]
    fn generates_a_project_again() {
        let folder = PathBuf::from(env::var_os("BLINKWRIGHT_IOC").expect("BLINKWRIGHT_IOC"));
        let first = generate(&folder, &|| false).unwrap();
        // Nothing has changed since then.
        let main = folder.join(if folder.join("Core").is_dir() {
            "Core/Src/main.c"
        } else {
            "Src/main.c"
        });
        let text = fs::read_to_string(&main).unwrap();
        fs::write(
            &main,
            text.replacen("HAL_Init();", "HAL_Init(); /* gone */", 1),
        )
        .unwrap();
        let second = generate(&folder, &|| false).unwrap();
        assert_eq!(first.file, second.file);
        assert_eq!(fs::read_to_string(&main).unwrap(), text);
        let name = main.strip_prefix(&folder).unwrap().display().to_string();
        assert!(second.changed.contains(&name), "{:?}", second.changed);
    }
}
