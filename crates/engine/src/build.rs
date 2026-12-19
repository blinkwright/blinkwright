//! Runs the build command of a project and understands the compiler's output.

use std::{
    io::{BufRead as _, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
    thread,
    time::Instant,
};

use api::{BuildReport, Problem};

use crate::server::{ClientId, Incoming};

/// Starts the build. The worker gets the output and at the end the report.
pub(crate) fn start(
    folder: &Path,
    command: String,
    compiler: Option<PathBuf>,
    client: ClientId,
    id: u64,
    worker: Sender<Incoming>,
) {
    let folder = folder.to_owned();
    thread::spawn(move || {
        let begin = Instant::now();
        worker.send(Incoming::Output(format!("$ {command}\n"))).ok();
        let (success, problems) = run(&folder, &command, compiler.as_deref(), &worker);
        let report = BuildReport {
            success,
            seconds: begin.elapsed().as_secs_f32(),
            problems,
        };
        worker.send(Incoming::Built(client, id, report)).ok();
    });
}

fn run(
    folder: &Path,
    command: &str,
    compiler: Option<&Path>,
    worker: &Sender<Incoming>,
) -> (bool, Vec<Problem>) {
    let mut shell = if cfg!(windows) {
        let mut shell = Command::new("cmd");
        shell.args(["/S", "/C", command]);
        shell
    } else {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", command]);
        shell
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        shell.creation_flags(CREATE_NO_WINDOW);
    }
    let child = shell
        .current_dir(folder)
        .env("PATH", tools::search_path_for_builds(compiler))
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
            return (false, Vec::new());
        }
    };
    let output = child.stdout.take().expect("piped");
    let errors = child.stderr.take().expect("piped");
    let problems = thread::scope(|scope| {
        let other = scope.spawn(|| follow(folder, errors, worker));
        let mut problems = follow(folder, output, worker);
        problems.extend(other.join().unwrap_or_default());
        problems
    });
    let success = child.wait().is_ok_and(|status| status.success());
    (success, problems)
}

fn follow(folder: &Path, stream: impl Read, worker: &Sender<Incoming>) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let text = String::from_utf8_lossy(&line).into_owned();
        if let Some(problem) = problem(folder, text.trim_end())
            && !problems.contains(&problem)
        {
            problems.push(problem);
        }
        worker.send(Incoming::Output(text)).ok();
        line.clear();
    }
    problems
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
