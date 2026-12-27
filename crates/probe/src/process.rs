//! A program of a manufacturer that runs beside the engine and never stays
//! behind.

use std::{
    io,
    path::Path,
    process::{Child, ChildStderr, Command, Stdio},
};

pub struct Process(Child);

impl Process {
    pub fn start(program: &Path, arguments: &[String]) -> io::Result<Self> {
        let mut command = command(program);
        command.args(arguments);
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        let process = Self(command.spawn()?);
        #[cfg(windows)]
        job::end_with_us(&process.0)?;
        Ok(process)
    }

    /// What it reports. Someone must read it, or it stops at some time. Only
    /// the first caller gets it.
    pub fn messages(&mut self) -> Option<ChildStderr> {
        self.0.stderr.take()
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if cfg!(not(unix)) {
            self.0.kill().ok();
        }
        // This also closes its input.
        self.0.wait().ok();
    }
}

/// A small shell script starts the program and waits until its input closes.
/// This happens also when the engine crashes. The program has two seconds to
/// end in order.
#[cfg(unix)]
fn command(program: &Path) -> Command {
    const SCRIPT: &str = r#"
exec 3<&0
"$0" "$@" </dev/null 3<&- &
program=$!
(read -r _ <&3; kill $program; sleep 2; kill -9 $program) >/dev/null 2>&1 &
guard=$!
exec 3<&- </dev/null
wait $program
kill $guard
"#;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", SCRIPT])
        .arg(program)
        .stdin(Stdio::piped());
    command
}

#[cfg(not(unix))]
fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    // The engine of the window has no console. Windows would open a black one
    // for the program.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Windows ends the programs of a job when its last handle closes. This happens
/// also when the engine crashes, so no program keeps a probe for itself.
#[cfg(windows)]
mod job {
    use std::{
        io, mem,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::Child,
        ptr,
        sync::OnceLock,
    };

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    pub fn end_with_us(child: &Child) -> io::Result<()> {
        static JOB: OnceLock<OwnedHandle> = OnceLock::new();
        let job = match JOB.get() {
            Some(job) => job,
            None => {
                let new = create()?;
                JOB.get_or_init(|| new)
            }
        };
        // SAFETY: Both handles are open as long as their owners live.
        succeeded(unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) })
    }

    fn create() -> io::Result<OwnedHandle> {
        // SAFETY: Without a name and attributes, it only returns a new handle,
        // which no other process inherits.
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: The handle is valid, and nothing else owns it.
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = mem::size_of_val(&limits) as u32;
        // SAFETY: The structure belongs to this class, and `size` is its size.
        succeeded(unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        })?;
        Ok(job)
    }

    fn succeeded(result: i32) -> io::Result<()> {
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests_of_windows {
    use std::{
        env, fs,
        os::windows::process::CommandExt as _,
        process, thread,
        time::{Duration, Instant},
    };

    use windows_sys::Win32::System::Console::GetConsoleWindow;

    use super::*;

    const FILE: &str = "BLINKWRIGHT_TEST_CRASH";
    const CONSOLE: &str = "BLINKWRIGHT_TEST_CONSOLE";
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    fn ping() -> Process {
        let root = env::var("SystemRoot").unwrap();
        let ping = Path::new(&root).join("System32/ping.exe");
        Process::start(&ping, &["-n".into(), "60".into(), "127.0.0.1".into()]).unwrap()
    }

    #[test]
    fn ends_the_program() {
        let mut process = ping();
        assert!(process.is_running());
        let start = Instant::now();
        drop(process);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// The other half of the next test: a program that crashes.
    #[test]
    fn crashes_if_asked() {
        if let Some(file) = env::var_os(FILE) {
            let process = ping();
            fs::write(file, process.0.id().to_string()).unwrap();
            process::abort();
        }
    }

    /// Tells whether it has a console that can be seen, if asked.
    #[test]
    fn tells_of_its_console_if_asked() {
        if let Some(file) = env::var_os(CONSOLE) {
            // SAFETY: It only returns a handle, which is not used.
            let has_window = !unsafe { GetConsoleWindow() }.is_null();
            fs::write(file, has_window.to_string()).unwrap();
        }
    }

    /// Stands for the engine of the window, which has no console.
    #[test]
    fn starts_a_program_if_asked() {
        if env::var_os(CONSOLE).is_some() {
            let own = env::current_exe().unwrap();
            let test = "process::tests_of_windows::tells_of_its_console_if_asked";
            let mut process = Process::start(&own, &["--exact".into(), test.into()]).unwrap();
            while process.is_running() {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    #[test]
    fn opens_no_window_for_a_program() {
        let file = env::temp_dir().join(format!("blinkwright-console-{}", process::id()));
        let ended = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "process::tests_of_windows::starts_a_program_if_asked",
            ])
            .env(CONSOLE, &file)
            .creation_flags(DETACHED_PROCESS)
            .output()
            .unwrap();
        assert!(ended.status.success());
        let has_window = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        assert_eq!(has_window, "false");
    }

    #[test]
    fn a_crash_ends_the_program_too() {
        let file = env::temp_dir().join(format!("blinkwright-crash-{}", process::id()));
        let crashed = Command::new(env::current_exe().unwrap())
            .args(["--exact", "process::tests_of_windows::crashes_if_asked"])
            .env(FILE, &file)
            .output()
            .unwrap();
        assert!(!crashed.status.success());
        let id = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        let runs = || {
            let filter = format!("PID eq {id}");
            let mut list = Command::new("tasklist");
            let list = list.args(["/NH", "/FI", &filter]).output().unwrap();
            String::from_utf8_lossy(&list.stdout).contains("PING.EXE")
        };
        let start = Instant::now();
        while runs() {
            assert!(start.elapsed() < Duration::from_secs(10), "{id} still runs");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use super::*;

    #[test]
    fn ends_the_program() {
        let sleep = Path::new("/bin/sleep");
        let mut process = Process::start(sleep, &["60".into()]).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(process.is_running());
        let start = Instant::now();
        drop(process);
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn notices_the_end() {
        let mut process = Process::start(Path::new("/usr/bin/true"), &[]).unwrap();
        let start = Instant::now();
        while process.is_running() {
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(10));
        }
    }
}
