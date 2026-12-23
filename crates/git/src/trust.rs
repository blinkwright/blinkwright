//! Which programs a repository can start.

use std::{fs, path::Path};

use sha2::{Digest as _, Sha256};

use crate::{Repository, Result, run};

/// The programs that the files of a repository name. Those from the settings
/// of the user are not here, because the user has chosen them already.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Programs {
    /// For people, such as `hook pre-commit`.
    pub names: Vec<String>,
    /// Changes when a program or its settings change.
    pub fingerprint: String,
}

impl Programs {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Setting {
    pub local: bool,
    pub key: String,
    pub value: String,
}

impl Repository {
    pub(crate) fn settings(&self) -> Result<Vec<Setting>> {
        let output = self.read(["config", "--list", "--show-scope", "--includes", "-z"])?;
        let mut parts = output.stdout.split(|byte| *byte == 0);
        let mut settings = Vec::new();
        while let (Some(scope), Some(entry)) = (parts.next(), parts.next()) {
            let entry = String::from_utf8_lossy(entry);
            // A key without a value means `true`.
            let (key, value) = entry.split_once('\n').unwrap_or((&entry, "true"));
            settings.push(Setting {
                local: matches!(scope, b"local" | b"worktree"),
                key: key.to_owned(),
                value: value.to_owned(),
            });
        }
        // These are our own.
        settings.retain(|setting| {
            !matches!(
                (setting.key.as_str(), setting.value.as_str()),
                ("core.fsmonitor", "false") | ("core.hookspath", "/dev/null")
            )
        });
        Ok(settings)
    }

    /// Everything that a command which writes could start.
    pub fn programs(&self) -> Result<Programs> {
        let settings = self.settings()?;
        let mut names = Vec::new();
        let mut hash = Sha256::new();
        for setting in settings.iter().filter(|s| s.local && starts_program(s)) {
            names.push(describe(&setting.key));
            for part in [&setting.key, &setting.value] {
                hash.update((part.len() as u64).to_le_bytes());
                hash.update(part);
            }
        }
        for (name, content) in self.hooks(&settings) {
            names.push(format!("hook {name}"));
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(&name);
            hash.update((content.len() as u64).to_le_bytes());
            hash.update(content);
        }
        names.sort();
        names.dedup();
        let fingerprint = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Ok(Programs { names, fingerprint })
    }

    /// The active hooks that came with the repository, with their content.
    fn hooks(&self, settings: &[Setting]) -> Vec<(String, Vec<u8>)> {
        let last = settings.iter().rfind(|s| s.key == "core.hookspath");
        let folder = match last {
            // Git replaces `~` only for the user, never inside a repository.
            Some(setting) if !setting.local && setting.value.starts_with('~') => return Vec::new(),
            Some(setting) => {
                let folder = self.root.join(&setting.value);
                let own = folder.starts_with(&self.root) || folder.starts_with(&self.common_dir);
                if !setting.local && !own {
                    return Vec::new();
                }
                folder
            }
            None => self.common_dir.join("hooks"),
        };
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let files = entries
            .map(|entry| entry.path())
            .filter(|path| is_hook(path));
        let mut hooks: Vec<_> = files
            .filter_map(|path| {
                let name = path.file_name()?.to_string_lossy().into_owned();
                Some((name, fs::read(&path).unwrap_or_default()))
            })
            .collect();
        hooks.sort();
        hooks
    }

    /// Settings that switch off the filters of the repository.
    pub(crate) fn without_filters(&self) -> Result<Vec<String>> {
        let mut settings = self.settings()?;
        settings.retain(|s| s.local && s.key.starts_with("filter."));
        let mut names: Vec<_> = settings
            .iter()
            .filter_map(|s| Some(s.key.strip_prefix("filter.")?.rsplit_once('.')?.0))
            .collect();
        names.sort();
        names.dedup();
        let mut arguments = Vec::new();
        for name in names {
            for (key, value) in [
                ("clean", ""),
                ("smudge", ""),
                ("process", ""),
                ("required", "false"),
            ] {
                arguments.push("-c".to_owned());
                arguments.push(format!("filter.{name}.{key}={value}"));
            }
        }
        Ok(arguments)
    }

    pub(crate) fn has_ssh_command(&self) -> Result<bool> {
        let chosen = ["GIT_SSH_COMMAND", "GIT_SSH", "SSH_ASKPASS"];
        if chosen.iter().any(|name| std::env::var_os(name).is_some()) {
            return Ok(true);
        }
        Ok(self.settings()?.iter().any(|s| s.key == "core.sshcommand"))
    }
}

fn is_hook(path: &Path) -> bool {
    let is_sample = path.extension().is_some_and(|e| e == "sample");
    !is_sample && path.is_file() && can_run(path)
}

#[cfg(unix)]
fn can_run(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(path).is_ok_and(|data| data.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn can_run(_: &Path) -> bool {
    true
}

/// Names of settings whose value is a program, or that let one start.
fn starts_program(setting: &Setting) -> bool {
    // Pager, editor and the tools for comparing are never started from here.
    const LAST: [&str; 17] = [
        "command",
        "program",
        "helper",
        "textconv",
        "driver",
        "clean",
        "smudge",
        "process",
        "askpass",
        "gitproxy",
        "uploadpack",
        "receivepack",
        "uploadarchive",
        "vcs",
        "hookspath",
        "sshcommand",
        "alternaterefscommand",
    ];
    let key = setting.key.as_str();
    let value = setting.value.trim();
    let last = key.rsplit('.').next().unwrap_or(key);
    if value.is_empty() {
        return false;
    }
    match last {
        // As a switch it means the monitor inside Git.
        "fsmonitor" => !matches!(
            value.to_ascii_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "on" | "off" | "0" | "1"
        ),
        "update" => key.starts_with("submodule.") && value.starts_with('!'),
        "defaultkeycommand" => true,
        "allow" => key.starts_with("protocol."),
        _ => LAST.contains(&last) || key.starts_with("hook."),
    }
}

fn describe(key: &str) -> String {
    let (section, rest) = key.split_once('.').unwrap_or((key, ""));
    let name = rest.rsplit_once('.').map_or(rest, |(name, _)| name);
    match section {
        "filter" | "hook" => format!("{section} {name}"),
        _ => format!("setting {key}"),
    }
}

/// For the arguments of commands that take paths from the standard input.
pub(crate) fn list(paths: &[std::path::PathBuf]) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend(run::bytes(path));
        list.push(0);
    }
    list
}
