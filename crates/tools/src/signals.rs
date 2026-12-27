//! What a program below Blinkwright takes over from it.

/// Lets all signals through to this thread, and so to what it starts next.
///
/// The window of macOS works on threads that block nearly all of them, and each
/// new process takes that over with all below it. CMake then waits forever for
/// a program that has ended, and Zephyr's Twister cannot end QEMU.
pub fn let_signals_through() {
    #[cfg(unix)]
    // SAFETY: the set is filled before it is used, and stays in this function.
    unsafe {
        let mut none = std::mem::zeroed();
        libc::sigemptyset(&raw mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const none, std::ptr::null_mut());
    }
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::{os::unix::process::ExitStatusExt as _, process::Command};

    use super::*;

    /// As the threads of the window on macOS do. Only for the calling thread.
    pub(crate) fn block(signals: &[libc::c_int]) {
        // SAFETY: the set is filled before it is used, and stays here.
        unsafe {
            let mut set = std::mem::zeroed();
            libc::sigemptyset(&raw mut set);
            for signal in signals {
                libc::sigaddset(&raw mut set, *signal);
            }
            libc::pthread_sigmask(libc::SIG_BLOCK, &raw const set, std::ptr::null_mut());
        }
    }

    #[test]
    fn what_is_started_gets_its_signals() {
        let asked = |signal: libc::c_int| {
            let mut shell = Command::new("/bin/sh");
            let status = shell.args(["-c", &format!("kill -{signal} $$; exit 0")]);
            status.status().unwrap().signal()
        };
        block(&[libc::SIGTERM, libc::SIGUSR1]);
        assert_eq!(asked(libc::SIGTERM), None);
        let_signals_through();
        for signal in [libc::SIGTERM, libc::SIGUSR1] {
            assert_eq!(asked(signal), Some(signal));
        }
    }

    /// `cmake` learns only from `SIGCHLD` that `sw_vers` has ended. A build with
    /// Zephyr then stood still for ever.
    #[test]
    fn cmake_can_ask_for_the_system() {
        let Some(cmake) = crate::find(crate::Tool::Cmake, None) else {
            eprintln!("skipped: CMake is missing");
            return;
        };
        let script = std::env::temp_dir().join(format!("system-{}.cmake", std::process::id()));
        let text = "cmake_host_system_information(RESULT found QUERY OS_PLATFORM)";
        std::fs::write(&script, text).unwrap();
        block(&[libc::SIGCHLD]);
        let_signals_through();
        let mut child = Command::new(cmake).arg("-P").arg(&script).spawn().unwrap();
        let begin = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if begin.elapsed() > std::time::Duration::from_secs(20) {
                child.kill().unwrap();
                child.wait().unwrap();
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        std::fs::remove_file(script).unwrap();
        assert!(status.expect("CMake never ended").success());
    }
}
