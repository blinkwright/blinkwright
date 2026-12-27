//! Looks for mistakes in the source with clang-tidy, without running anything
//! on the chip.
//!
//! clang-tidy reads the calls of the last build. They are for GCC, so it gets
//! a copy of them with only what Clang understands. Nothing in the project
//! changes.

mod choice;
mod hints;
mod later;
mod misra;

pub use choice::{
    MisraChange, MisraRule, PROFILES, choose_misra, choose_misra_profile, misra_rules,
    switch_misra_rule,
};

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU32, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use project::Project;
use regex::Regex;
use serde::Serialize;
use serde_json::json;

use crate::build_plan::{Entry, build_folder, changed_since, entries};

/// Used if the project has no `.clang-tidy`. What is left out complains about
/// normal firmware: registers have fixed addresses, and names that begin with
/// two underscores belong to CMSIS. Macros of Zephyr have equal branches, and
/// nearly each calculation turns an `int` into a `float`.
const CHECKS: &str = "-*,clang-analyzer-*,bugprone-*,cert-*,\
    -clang-analyzer-core.FixedAddressDereference,\
    -clang-analyzer-security.insecureAPI.DeprecatedOrUnsafeBufferHandling,\
    -bugprone-easily-swappable-parameters,-bugprone-reserved-identifier,\
    -bugprone-branch-clone,-bugprone-narrowing-conversions,\
    -cert-dcl37-c,-cert-dcl51-cpp,-cert-err33-c";
/// Folders with code of others.
const FOREIGN: [&str; 6] = [
    "Drivers",
    "Middlewares",
    "managed_components",
    "third_party",
    "generated",
    "_deps",
];
/// For one file.
const TIME_LIMIT: Duration = Duration::from_secs(120);
const CHECK: Duration = Duration::from_millis(20);
const MOST_JOBS: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    /// Relative to the project.
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub error: bool,
    pub message: String,
    pub rules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Unread {
    pub file: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// Such as `clang-tidy 22.1.8`.
    pub tool: String,
    /// The file with the rules, or `None` for those of Blinkwright.
    pub rules: Option<PathBuf>,
    /// Files that were checked completely.
    pub checked: usize,
    /// Clang did not understand these, so mistakes in them can be missing.
    pub unread: Vec<Unread>,
    /// Compiled files in folders with code of others.
    pub skipped: usize,
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        let count = |count: usize, name: &str| match count {
            1 => format!("1 {name}"),
            _ => format!("{count} {name}s"),
        };
        let found = match self.findings.len() {
            0 => "Nothing found".into(),
            found => count(found, "finding"),
        };
        let mut text = format!("{found} in {}", count(self.checked, "file"));
        if !self.unread.is_empty() {
            text += &format!(". {} not checked", count(self.unread.len(), "file"));
        }
        text
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rules {
    /// Probable mistakes, with clang-tidy.
    #[default]
    Mistakes,
    /// MISRA C in the edition that the project names, with Cppcheck.
    Misra,
}

/// A file with the call that Clang understands.
struct Source {
    path: PathBuf,
    name: String,
    entry: serde_json::Value,
}

/// Checks the files of the project that the last build compiled, or only
/// `wanted`. `stop` is asked again and again, and ends the work.
pub fn run(
    folder: &Path,
    wanted: &[PathBuf],
    which: Rules,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Report, String> {
    let is_misra = which == Rules::Misra;
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let project = Project::load(&folder).map_err(|e| e.to_string())?;
    if is_misra && !project.analysis.wants_misra() {
        return Err(choice::OFF.into());
    }
    let settings = settings::folder().map(|folder| folder.join("settings.toml"));
    let settings = settings.and_then(|path| settings::Settings::load(&path).ok());
    let chosen = settings.map(|settings| settings.tools).unwrap_or_default();
    let program = match which {
        Rules::Misra => tools::cppcheck().ok_or(misra::MISSING)?,
        Rules::Mistakes => tools::clang_tidy(chosen.clangd.as_deref()).ok_or(
            "clang-tidy was not found. Install LLVM, for example with `brew install llvm`, or \
             put clang-tidy beside the clangd of the settings.",
        )?,
    };
    let built = project::program_file(&folder, &project);
    let build = build_folder(&folder, built.as_deref())
        .ok_or("Build the project once, so that the calls of the compiler are known. This needs a project with CMake or a makefile.")?;
    let all = entries(&build.join("compile_commands.json"))?;
    let mut report = Report {
        tool: version(&program, is_misra),
        rules: rules(&folder).filter(|_| !is_misra),
        checked: 0,
        unread: Vec::new(),
        skipped: 0,
        findings: Vec::new(),
        notes: Vec::new(),
    };
    let own = choose(&folder, &build, all, wanted, &mut report)?;
    let named: Vec<_> = own.iter().map(|(path, ..)| path.clone()).collect();
    if changed_since(&folder, &build) {
        let note = "The build files changed after the last build. Build again to check with them.";
        report.notes.push(note.into());
    }
    let sources = translate(own, chosen.compiler.as_deref(), is_misra, &mut report);
    let database = Database::new(&sources)?;
    if is_misra {
        if let Some(text) = macros(&sources, chosen.compiler.as_deref()) {
            fs::write(database.0.join("compiler.h"), text).map_err(|e| e.to_string())?;
        }
        let job = misra::Job {
            program: &program,
            folder: &folder,
            work: &database.0,
            sources: &sources,
            wanted: &project.analysis,
            is_premium: report.tool.contains("Premium"),
        };
        job.check(stop, &mut report)?;
    } else {
        check(&program, &folder, &database, &sources, stop, &mut report)?;
    }
    // Headers that others wrote or a program made.
    let build = dunce::canonicalize(&build).unwrap_or(build);
    report.findings.retain(|finding| {
        let path = folder.join(&finding.file);
        named.contains(&path) || !(is_foreign(Path::new(&finding.file)) || path.starts_with(&build))
    });
    if is_misra && wanted.is_empty() {
        leave_out_generated(&folder, &mut report);
    }
    Ok(report)
}

/// Nobody corrects a file that a program writes again. The files were read all
/// the same, because some rules compare them with those of the user.
fn leave_out_generated(folder: &Path, report: &mut Report) {
    let generated = project::Generated::of(folder);
    let before = report.findings.len();
    report.findings.retain(|one| !generated.has(&one.file));
    let left_out = before - report.findings.len();
    if left_out > 0 {
        let word = if left_out == 1 { "finding" } else { "findings" };
        report.notes.push(format!(
            "{left_out} {word} in generated files left out. Name such a file to see them."
        ));
    }
}

/// What the compiler defines by itself, such as `__ARM_ARCH_7EM__`. Headers of
/// vendors refuse to work without it.
fn macros(sources: &[Source], compiler: Option<&Path>) -> Option<Vec<u8>> {
    let call = sources.first()?.entry["arguments"].as_array()?;
    let mut call = call.iter().filter_map(|part| part.as_str());
    let program = Path::new(call.next()?);
    let trusted = tools::compiler_folders(compiler);
    if !trusted
        .iter()
        .any(|folder| Some(&**folder) == program.parent())
    {
        return None;
    }
    let machine = call.filter(|part| part.starts_with("-m") || part.starts_with("-std="));
    let output = tools::background(program)
        .args(machine)
        .args(["-dM", "-E", "-x", "c", NOTHING])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn version(program: &Path, is_misra: bool) -> String {
    let output = tools::background(program).arg("--version").output();
    let text = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let text = text.unwrap_or_default();
    let (name, before) = match is_misra {
        true => ("Cppcheck", "Cppcheck "),
        false => ("clang-tidy", "version "),
    };
    let number = text.split_once(before).map(|(_, rest)| rest);
    let number = number.and_then(|rest| rest.split_whitespace().find(|w| w.contains('.')));
    let name = match is_misra && text.contains("Premium") {
        true => "Cppcheck Premium",
        false => name,
    };
    format!("{name} {}", number.unwrap_or("of an unknown version"))
}

/// clang-tidy takes the first one that it finds on the way up.
fn rules(folder: &Path) -> Option<PathBuf> {
    let files = folder.ancestors().map(|folder| folder.join(".clang-tidy"));
    files.into_iter().find(|file| file.is_file())
}

/// The files that the user can change. Those of vendors have too many
/// findings to see one's own.
fn choose(
    folder: &Path,
    build: &Path,
    all: Vec<Entry>,
    wanted: &[PathBuf],
    report: &mut Report,
) -> Result<Vec<(PathBuf, String, Entry)>, String> {
    let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut wanted: BTreeSet<_> = wanted.iter().map(|path| real(&folder.join(path))).collect();
    let takes_all = wanted.is_empty();
    let build = real(build);
    let mut own = BTreeMap::new();
    for entry in all {
        let path = real(&entry.directory.join(&entry.file));
        let language = path.extension().and_then(|kind| kind.to_str());
        if !matches!(language, Some("c" | "cc" | "cpp" | "cxx" | "C")) || path.starts_with(&build) {
            continue;
        }
        let inside = path.strip_prefix(folder).ok();
        let name = inside.map_or_else(|| path.display().to_string(), in_project);
        let is_foreign = inside.is_some_and(is_foreign);
        if wanted.remove(&path) || (takes_all && inside.is_some() && !is_foreign) {
            own.entry(path.clone()).or_insert((path, name, entry));
        } else if takes_all && is_foreign {
            report.skipped += 1;
        }
    }
    if let Some(path) = wanted.first() {
        return Err(format!(
            "The last build did not compile {}. Name a .c or .cpp file of the program.",
            path.strip_prefix(folder).unwrap_or(path).display()
        ));
    }
    if own.is_empty() {
        return Err(
            "The last build compiled no C or C++ file in the folder of this project. Name the \
             files to check."
                .into(),
        );
    }
    Ok(own.into_values().collect())
}

fn is_foreign(path: &Path) -> bool {
    let foreign = |part: Component| {
        let name = part.as_os_str().to_string_lossy();
        // STM32CubeMX2 has folders such as `stm32c5xx_drivers`.
        FOREIGN.contains(&&*name) || (name.starts_with("stm32") && name.ends_with("_drivers"))
    };
    path.components().any(foreign)
}

fn translate(
    own: Vec<(PathBuf, String, Entry)>,
    compiler: Option<&Path>,
    is_misra: bool,
    report: &mut Report,
) -> Vec<Source> {
    let trusted = tools::compiler_folders(compiler);
    let mut headers = Headers::new(trusted);
    let mut sources = Vec::new();
    for (path, name, entry) in own {
        let arguments = match (entry.arguments, entry.command) {
            (Some(arguments), _) => arguments,
            (None, command) => split(&command.unwrap_or_default(), cfg!(windows)),
        };
        let arguments = expand(arguments, &entry.directory);
        let is_c = path.extension().is_some_and(|kind| kind == "c");
        if is_misra && !is_c {
            let why = "MISRA C is only for C.".into();
            report.unread.push(Unread { file: name, why });
            continue;
        }
        let translated = match is_misra {
            // Cppcheck does not care about the processor, and has its own
            // knowledge of the C library.
            true => for_clang(&arguments, &path, None),
            false => for_clang(&arguments, &path, Some(&mut headers)),
        };
        match translated {
            Ok(arguments) => sources.push(Source {
                entry: json!({
                    "directory": entry.directory,
                    "file": path,
                    "arguments": arguments,
                }),
                path,
                name,
            }),
            Err(why) => report.unread.push(Unread { file: name, why }),
        }
    }
    sources
}

/// Splits a command like a shell. On Windows, `\` separates folders.
fn split(command: &str, windows: bool) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quote != Some('\'') => {
                let next = chars.peek().copied();
                let escapes = match (windows, quote) {
                    (true, _) => next == Some('"'),
                    (false, Some(_)) => matches!(next, Some('"' | '\\' | '$' | '`')),
                    (false, None) => next.is_some(),
                };
                let c = if escapes {
                    chars.next().unwrap_or(c)
                } else {
                    c
                };
                word.get_or_insert_default().push(c);
            }
            '"' | '\'' if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() && !(windows && c == '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            c if c.is_whitespace() && quote.is_none() => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// ESP-IDF puts options into files, named with an `@`.
fn expand(arguments: Vec<String>, directory: &Path) -> Vec<String> {
    let read = |argument: String| {
        let file = argument.strip_prefix('@').map(|file| directory.join(file));
        match file.and_then(|file| fs::read_to_string(file).ok()) {
            Some(text) => split(&text, false),
            None => vec![argument],
        }
    };
    arguments.into_iter().flat_map(read).collect()
}

/// Options with a value in the next argument.
const PAIRS: [&str; 7] = [
    "-I", "-D", "-U", "-isystem", "-iquote", "-include", "-imacros",
];
/// Options that change what the source means.
const KEPT: [&str; 14] = [
    "-std=",
    "-mcpu=",
    "-march=",
    "-mabi=",
    "-mfpu=",
    "-mfloat-abi=",
    "--target=",
    "-fshort-enums",
    "-fno-short-enums",
    "-fsigned-char",
    "-funsigned-char",
    "-fno-exceptions",
    "-fno-rtti",
    "-ffreestanding",
];

/// GCC knows many options that Clang takes as an error, so only those stay
/// that change the meaning of the source.
fn for_clang(
    arguments: &[String],
    path: &Path,
    headers: Option<&mut Headers>,
) -> Result<Vec<String>, String> {
    let compiler = arguments.first().ok_or("The build has no call for it.")?;
    let mut kept = Vec::new();
    let mut rest = arguments[1..].iter();
    while let Some(argument) = rest.next() {
        if PAIRS.contains(&argument.as_str()) {
            // Zephyr names the headers of GCC itself.
            let value = rest.next().filter(|value| !is_of_gcc(value));
            kept.extend(value.map(|_| argument.clone()));
            kept.extend(value.cloned());
        } else if PAIRS.iter().any(|option| argument.starts_with(option))
            || KEPT.iter().any(|option| argument.starts_with(option))
            || ["-mthumb", "-mcmse"].contains(&argument.as_str())
        {
            kept.push(plain_march(argument));
        }
    }
    let name = Path::new(compiler)
        .file_stem()
        .and_then(|name| name.to_str());
    let name = name.unwrap_or_default();
    if name.starts_with("xtensa") && headers.is_some() {
        return Err("clang-tidy does not know the Xtensa cores of this chip.".into());
    }
    let is_32 = kept.iter().any(|option| option.starts_with("-march=rv32"));
    let target = match name {
        _ if name.starts_with("arm-") => Some("arm-none-eabi"),
        _ if name.starts_with("riscv") && (is_32 || name.starts_with("riscv32")) => {
            Some("riscv32-unknown-elf")
        }
        _ if name.starts_with("riscv") => Some("riscv64-unknown-elf"),
        _ => None,
    };
    let mut result = vec![compiler.clone()];
    result.extend(target.map(|target| format!("--target={target}")));
    result.extend(kept);
    let folders = headers.map(|headers| headers.of(arguments, path));
    for folder in folders.unwrap_or_default() {
        result.extend(["-isystem".into(), folder]);
    }
    result.extend(["-c".into(), path.display().to_string()]);
    Ok(result)
}

/// Clang does not know the extensions of single vendors, such as `_xesploop`.
fn plain_march(argument: &str) -> String {
    let Some(name) = argument.strip_prefix("-march=rv") else {
        return argument.to_owned();
    };
    let parts = name.split('_').filter(|part| !part.starts_with('x'));
    format!("-march=rv{}", parts.collect::<Vec<_>>().join("_"))
}

/// The folders with the headers of the C library, which only GCC knows.
struct Headers {
    /// A project can name any program as its compiler. Only known ones run.
    trusted: Vec<PathBuf>,
    known: BTreeMap<Vec<String>, Vec<String>>,
}

impl Headers {
    fn new(trusted: Vec<PathBuf>) -> Self {
        let known = BTreeMap::new();
        Self { trusted, known }
    }

    fn of(&mut self, arguments: &[String], path: &Path) -> Vec<String> {
        let compiler = Path::new(&arguments[0]);
        let is_known = |parent: &Path| self.trusted.iter().any(|folder| folder == parent);
        if !compiler.parent().is_some_and(is_known) {
            return Vec::new();
        }
        let chooses = |argument: &&String| {
            let start = ["-m", "--specs", "-specs", "--sysroot"];
            start.iter().any(|option| argument.starts_with(option))
        };
        let is_c = path.extension().is_some_and(|kind| kind == "c");
        let mut call = vec![arguments[0].clone()];
        call.extend(arguments[1..].iter().filter(chooses).cloned());
        call.extend(["-E", "-v", "-x", if is_c { "c" } else { "c++" }].map(String::from));
        self.known
            .entry(call)
            .or_insert_with_key(|call| ask(call))
            .clone()
    }
}

const NOTHING: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

fn ask(call: &[String]) -> Vec<String> {
    let mut command = tools::background(&call[0]);
    command.args(&call[1..]).arg(NOTHING).stdin(Stdio::null());
    let Ok(output) = command.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    let lines = text
        .lines()
        .skip_while(|l| !l.starts_with("#include <...>"));
    let folders = lines.skip(1).take_while(|line| line.starts_with(' '));
    let folders = folders.filter_map(|line| dunce::canonicalize(line.trim()).ok());
    let folders = folders.map(|folder| folder.display().to_string());
    folders.filter(|folder| !is_of_gcc(folder)).collect()
}

/// Clang has its own headers for the instructions of a processor.
fn is_of_gcc(folder: &str) -> bool {
    let parts = folder.replace('\\', "/");
    parts.contains("/lib/gcc/") && !parts.contains("/c++")
}

/// The calls for clang-tidy, in a folder that goes away again.
struct Database(PathBuf);

impl Database {
    fn new(sources: &[Source]) -> Result<Self, String> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("blinkwright-analysis-{}-{number}", std::process::id());
        let folder = env::temp_dir().join(name);
        let cannot = |error| format!("Cannot write to {}: {error}", folder.display());
        fs::create_dir(&folder).map_err(cannot)?;
        let database = Self(folder.clone());
        let entries: Vec<_> = sources.iter().map(|source| &source.entry).collect();
        let text = serde_json::to_string(&entries).expect("valid JSON");
        fs::write(folder.join("compile_commands.json"), text).map_err(cannot)?;
        Ok(database)
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

/// Half of the processor stays free for the editor.
fn jobs() -> usize {
    let cores = thread::available_parallelism().map_or(1, |count| count.get() / 2);
    cores.clamp(1, MOST_JOBS)
}

fn check(
    program: &Path,
    folder: &Path,
    database: &Database,
    sources: &[Source],
    stop: &(dyn Fn() -> bool + Sync),
    report: &mut Report,
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::new());
    let has_rules = report.rules.is_some();
    thread::scope(|scope| {
        for _ in 0..jobs() {
            scope.spawn(|| {
                while !stop() {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(source) = sources.get(index) else {
                        break;
                    };
                    let output = database.0.join(format!("{index}.txt"));
                    let result = one(program, folder, database, source, &output, has_rules, stop);
                    let mut results = results.lock().expect("no job panics");
                    results.push((index, result));
                }
            });
        }
    });
    if stop() {
        return Err("The analysis was cancelled.".into());
    }
    let mut results = results.into_inner().expect("no job panics");
    results.sort_by_key(|(index, _)| *index);
    for (index, result) in results {
        let name = sources[index].name.clone();
        match result {
            Ok(text) => add(report, folder, name, &text),
            Err(why) => report.unread.push(Unread { file: name, why }),
        }
    }
    let place = |f: &Finding| (!f.error, f.file.clone(), f.line, f.column);
    report.findings.sort_by_key(place);
    // Several files include the same header.
    report.findings.dedup();
    Ok(())
}

fn one(
    program: &Path,
    folder: &Path,
    database: &Database,
    source: &Source,
    output: &Path,
    has_rules: bool,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<String, String> {
    let file = fs::File::create(output).map_err(|error| error.to_string())?;
    let mut command = tools::background(program);
    command.arg("--quiet").arg("-p").arg(&database.0);
    if !has_rules {
        let own = regex::escape(&folder.display().to_string());
        command.arg(format!("--checks={CHECKS}"));
        command.arg(format!("--header-filter=^{own}"));
    }
    command.arg(&source.path).current_dir(folder);
    command
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(Stdio::null());
    let cannot = |error| format!("clang-tidy did not run: {error}");
    let mut child = command.spawn().map_err(cannot)?;
    let end = Instant::now() + TIME_LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(cannot)? {
            break status;
        }
        if stop() || Instant::now() > end {
            child.kill().ok();
            child.wait().ok();
            return Err("clang-tidy took longer than two minutes.".into());
        }
        thread::sleep(CHECK);
    };
    let text = fs::read(output).map_err(cannot)?;
    let text = String::from_utf8_lossy(&text).into_owned();
    // It also fails if a rule counts as an error, and then says so.
    if !status.success() && !FINDING.is_match(&text) {
        return Err("clang-tidy stopped without a result. Check the file .clang-tidy.".into());
    }
    Ok(text)
}

static FINDING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(.+?):([0-9]+):([0-9]+): (warning|error): (.+) \[([^\[\] ]+)\]\r?$").unwrap()
});

/// The linker script makes symbols such as `_bss_start`. The startup code walks
/// from one to the next, which looks like leaving a variable.
fn is_linker_symbol(message: &str) -> bool {
    message.starts_with("Out of bound access") && message.contains(" of '_")
}

/// The name of a file seen from the project, with `/` on each system. Scripts and
/// assistants compare it with those that they know.
fn in_project(file: &Path) -> String {
    let parts = file.components().map(|part| part.as_os_str());
    let parts: Vec<_> = parts.map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

fn add(report: &mut Report, folder: &Path, name: String, text: &str) {
    let mut problem = None;
    for found in FINDING.captures_iter(text) {
        let path = Path::new(&found[1]);
        let real = dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let number = |index: usize| found[index].parse().unwrap_or(1);
        let rules: Vec<_> = found[6].split(',').map(String::from).collect();
        if rules.iter().any(|rule| rule == "clang-diagnostic-error") {
            let place = format!("{}:{}", real.display(), number(2));
            let place = place.trim_start_matches(&*folder.display().to_string());
            let place = place.trim_start_matches(['/', '\\']);
            problem.get_or_insert(format!("{place}: {}", &found[5]));
            continue;
        }
        let name = match real.strip_prefix(folder) {
            Ok(short) => in_project(short),
            Err(_) if real.ends_with(&name) => name.clone(),
            Err(_) => continue,
        };
        if report.rules.is_none() && is_linker_symbol(&found[5]) {
            continue;
        }
        report.findings.push(Finding {
            file: name,
            line: number(2),
            column: number(3),
            error: &found[4] == "error",
            message: found[5].to_owned(),
            rules,
        });
    }
    match problem {
        Some(why) => report.unread.push(Unread { file: name, why }),
        None => report.checked += 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_the_same_name_on_each_system() {
        let file: PathBuf = ["src", "drivers", "main.c"].iter().collect();
        assert_eq!(in_project(&file), "src/drivers/main.c");
    }

    #[test]
    fn splits_commands_like_the_shell_of_each_system() {
        let words = |text, windows| split(text, windows).join("|");
        assert_eq!(
            words(r#"gcc "-DA=\"b c\"" 'd e' f\ g "" "#, false),
            r#"gcc|-DA="b c"|d e|f g|"#
        );
        assert_eq!(
            words(r#"C:\bin\gcc.exe "-IC:\a b" -DA=\"x\""#, true),
            r#"C:\bin\gcc.exe|-IC:\a b|-DA="x""#
        );
    }

    #[test]
    fn keeps_only_what_clang_understands() {
        let call = |text: &str| {
            let mut headers = Headers::new(Vec::new());
            let result = for_clang(&split(text, false), Path::new("/p/a.c"), Some(&mut headers));
            result.map(|arguments| arguments.join(" "))
        };
        assert_eq!(
            call(
                "/x/arm-none-eabi-gcc -mcpu=cortex-m4 -mthumb --specs=nano.specs -Ia -I b -DX \
                 -fno-reorder-functions -Werror -Wa,-x -Og -std=gnu11 -o a.o -c a.c"
            )
            .unwrap(),
            "/x/arm-none-eabi-gcc --target=arm-none-eabi -mcpu=cortex-m4 -mthumb -Ia -I b -DX \
             -std=gnu11 -c /p/a.c"
        );
        let risc = call("riscv32-esp-elf-gcc -march=rv32imac_zicsr_xesploop -c a.c").unwrap();
        assert!(risc.contains("--target=riscv32-unknown-elf -march=rv32imac_zicsr -c"));
        assert!(call("xtensa-esp32s3-elf-gcc -c a.c").is_err());
    }

    #[test]
    fn reads_findings_and_says_what_was_not_checked() {
        let folder = Path::new("/p");
        let mut report = Report {
            tool: String::new(),
            rules: None,
            checked: 0,
            unread: Vec::new(),
            skipped: 0,
            findings: Vec::new(),
            notes: Vec::new(),
        };
        let text = "/p/src/a.c:3:9: warning: x is [odd] [bugprone-a,cert-b]\n    3 | x\n\
                    /p/src/a.c:2:1: note: here\n\
                    /p/src/a.c:4:2: warning: Out of bound access to memory after the end of \
                    '_bss_start' [clang-analyzer-security.ArrayBound]\n/sdk/b.h:1:1: warning: y [bugprone-c]\n";
        add(&mut report, folder, "src/a.c".into(), text);
        let found = &report.findings[..];
        assert_eq!((found.len(), found[0].line, found[0].column), (1, 3, 9));
        assert_eq!(found[0].message, "x is [odd]");
        assert_eq!(found[0].rules, ["bugprone-a", "cert-b"]);
        assert_eq!(report.summary(), "1 finding in 1 file");

        let text = "/p/src/c.c:1:10: error: 'x.h' file not found [clang-diagnostic-error]\n";
        add(&mut report, folder, "src/c.c".into(), text);
        assert_eq!(report.unread[0].why, "src/c.c:1: 'x.h' file not found");
        assert_eq!(report.summary(), "1 finding in 1 file. 1 file not checked");
    }
}
