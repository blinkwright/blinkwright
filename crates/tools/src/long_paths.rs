//! Windows gives a program paths of more than 259 letters only if a setting of
//! the whole computer allows it. Compilers need them in deep folders, and they
//! can only be allowed by an administrator. Windows asks, not Blinkwright.

use std::{io, path::PathBuf};

const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem";
const NAME: &str = "LongPathsEnabled";

/// Whether Windows allows long paths. Programs that start from now on use it.
pub fn long_paths_allowed() -> bool {
    let mut ask = crate::background("reg");
    ask.args(["query", KEY, "/v", NAME]);
    let answer = ask.output().map(|output| output.stdout);
    answer.is_ok_and(|text| String::from_utf8_lossy(&text).contains("0x1"))
}

/// Switches the setting on. Windows asks for the permission in a window of its
/// own, and this waits for the answer.
pub fn allow_long_paths() -> io::Result<()> {
    if cfg!(not(windows)) {
        return Err(io::Error::other("only Windows limits the length of paths"));
    }
    if long_paths_allowed() {
        return Ok(());
    }
    // With their whole path, so that no other program of that name gets the rights.
    let mut ask = crate::background(system("WindowsPowerShell/v1.0/powershell.exe"));
    ask.args(["-NoProfile", "-NonInteractive", "-Command"]);
    let output = ask
        .arg(elevated(&system("reg.exe").display().to_string()))
        .output()?;
    if output.status.success() && long_paths_allowed() {
        return Ok(());
    }
    Err(io::Error::other(
        "Windows still does not allow long paths. It asks for the permission of an administrator, \
         so answer Yes there, or move the project to a shorter folder, such as C:\\work",
    ))
}

fn system(program: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32").join(program)
}

/// One change of the registry, and nothing else, with more rights.
fn elevated(reg: &str) -> String {
    format!(
        "$ErrorActionPreference = 'Stop'; $change = Start-Process -FilePath '{reg}' -Verb RunAs \
         -WindowStyle Hidden -Wait -PassThru -ArgumentList 'add','{KEY}','/v','{NAME}',\
         '/t','REG_DWORD','/d','1','/f'; exit $change.ExitCode"
    )
}

#[cfg(test)]
mod tests {
    use super::elevated;

    #[test]
    fn changes_only_the_one_setting() {
        let command = elevated(r"C:\Windows\System32\reg.exe");
        assert_eq!(command.matches("Start-Process").count(), 1);
        assert!(command.contains(r"-FilePath 'C:\Windows\System32\reg.exe' -Verb RunAs"));
        assert!(command.contains(
            r"'add','HKLM\SYSTEM\CurrentControlSet\Control\FileSystem','/v','LongPathsEnabled','/t','REG_DWORD','/d','1','/f'"
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_need_nothing() {
        assert!(super::allow_long_paths().is_err());
    }
}
