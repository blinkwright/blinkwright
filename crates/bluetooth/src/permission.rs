//! macOS ends a program that uses Bluetooth if the app that started it, such as
//! a terminal, does not say why it wants that. The engine must not end with a
//! debugger attached, so another process tries first.

use std::io;

/// The argument that lets a program only try whether Bluetooth is allowed.
pub const CHECK: &str = "bluetooth-check";

pub(crate) fn denied() -> io::Error {
    let text = match cfg!(target_os = "macos") {
        true => {
            "macOS does not allow Bluetooth here. Allow it for Blinkwright in System Settings → \
             Privacy & Security → Bluetooth, and start it again. On the command line, open the \
             project in the window of Blinkwright first: both then use the permission of the \
             window"
        }
        false => "Bluetooth is not allowed for this user",
    };
    io::Error::new(io::ErrorKind::PermissionDenied, text)
}

/// Returns `None` in a normal start.
pub fn serve_check() -> Option<io::Result<()>> {
    let mut arguments = std::env::args_os().skip(1);
    (arguments.next()? == CHECK).then(system::ask)
}

#[cfg(target_os = "macos")]
pub(crate) use system::check;

#[cfg(not(target_os = "macos"))]
pub(crate) fn check() -> io::Result<()> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
mod system {
    pub(crate) fn ask() -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::{
        io,
        process::{Command, Stdio},
        sync::Mutex,
        thread,
        time::{Duration, Instant},
    };

    use btleplug::{api::Manager as _, platform::Manager};
    use objc2_core_bluetooth::{CBManager, CBManagerAuthorization};

    use super::{CHECK, denied};

    /// The user reads the question of macOS and answers it.
    const LONGEST: Duration = Duration::from_secs(60);

    fn state() -> CBManagerAuthorization {
        // SAFETY: a question without arguments that every macOS since 10.15
        // answers, from any thread.
        unsafe { CBManager::authorization_class() }
    }

    /// Brings the question of macOS, and waits for the answer.
    pub(crate) fn ask() -> io::Result<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        // The question comes with the first use, not with the state.
        let _adapters = runtime.block_on(async {
            let manager = Manager::new().await?;
            manager.adapters().await
        });
        let begin = Instant::now();
        while begin.elapsed() < LONGEST {
            match state() {
                CBManagerAuthorization::AllowedAlways => return Ok(()),
                CBManagerAuthorization::NotDetermined => {
                    thread::sleep(Duration::from_millis(100));
                }
                _ => return Err(denied()),
            }
        }
        Err(denied())
    }

    /// Only once, because the answer stays while a program runs.
    pub(crate) fn check() -> io::Result<()> {
        static IS_ALLOWED: Mutex<bool> = Mutex::new(false);
        let mut is_allowed = IS_ALLOWED.lock().unwrap_or_else(|lock| lock.into_inner());
        if !*is_allowed {
            let tried = Command::new(std::env::current_exe()?)
                .arg(CHECK)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?;
            if !tried.success() {
                return Err(denied());
            }
            *is_allowed = true;
        }
        Ok(())
    }
}
