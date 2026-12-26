//! Only a local user can enable build programs. Never import them from a repository.
use crate::{folder, write};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Hooks {
    pub before: Stage,
    pub after: Stage,
}

/// Keep the single argument array accepted by existing projects and scripts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Stage {
    Single(Vec<String>),
    Ordered(Vec<Program>),
}

impl Default for Stage {
    fn default() -> Self {
        Self::Single(Vec::new())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub args: Vec<String>,
    /// Relative to the project, or an explicitly approved absolute directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u32,
    #[serde(default)]
    pub on_failure: FailurePolicy,
}

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum FailurePolicy {
    #[default]
    Stop,
    ContinueStage,
}

fn default_timeout() -> u32 {
    120
}

impl Program {
    pub fn new(args: Vec<String>) -> Self {
        Self {
            args,
            cwd: None,
            timeout_seconds: default_timeout(),
            on_failure: FailurePolicy::Stop,
        }
    }

    /// Without a folder, a time limit or a rule of its own.
    pub fn is_plain(&self) -> bool {
        let usual = Self::new(Vec::new());
        self.cwd.is_none()
            && self.timeout_seconds == usual.timeout_seconds
            && self.on_failure == usual.on_failure
    }

    fn check(&self) -> Result<(), String> {
        if self.args.is_empty() {
            return Err("Give each hook an absolute program path.".into());
        }
        validate(&self.args)?;
        if !(1..=3600).contains(&self.timeout_seconds) {
            return Err("Set a hook timeout between 1 and 3600 seconds.".into());
        }
        if self.cwd.as_ref().is_some_and(|path| {
            path.as_os_str().is_empty() || path.to_string_lossy().contains(['\0', '\r', '\n'])
        }) {
            return Err("Use a nonempty, single-line working directory.".into());
        }
        Ok(())
    }

    pub fn directory(&self, root: &Path) -> PathBuf {
        self.cwd
            .as_ref()
            .map_or_else(|| root.to_owned(), |path| root.join(path))
    }
}

impl Stage {
    /// One plain program stays the single array that older versions wrote.
    pub fn from_programs(mut programs: Vec<Program>) -> Self {
        match programs.as_mut_slice() {
            [] => Self::default(),
            [one] if one.is_plain() => Self::Single(std::mem::take(&mut one.args)),
            _ => Self::Ordered(programs),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Single(args) => usize::from(!args.is_empty()),
            Self::Ordered(programs) => programs.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn programs(&self) -> Vec<Program> {
        match self {
            Self::Single(args) if args.is_empty() => Vec::new(),
            Self::Single(args) => vec![Program::new(args.clone())],
            Self::Ordered(programs) => programs.clone(),
        }
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Self::Single(args) => validate(args),
            Self::Ordered(programs) => programs.iter().try_for_each(Program::check),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Local {
    root: PathBuf,
    hooks: Hooks,
}

fn location(root: &Path) -> io::Result<PathBuf> {
    let dir = folder()
        .ok_or_else(|| io::Error::other("Set BLINKWRIGHT_CONFIG to a private settings folder."))?;
    // Stable filename across compiler upgrades. Always verify the full path on read.
    let key = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |k, b| {
            (k ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        });
    Ok(dir.join("hooks").join(format!("{key:016x}.toml")))
}

impl Hooks {
    pub fn parse(text: &str) -> Result<Stage, String> {
        if text.trim().is_empty() {
            return Ok(Stage::default());
        }
        let stage: Stage = serde_json::from_str(text).map_err(|_| {
            "Use a JSON argument array or an ordered array of hook objects with args, cwd, timeout_seconds and on_failure.".to_owned()
        })?;
        stage.check()?;
        Ok(stage)
    }

    pub fn load(folder: &Path) -> io::Result<Self> {
        let root = dunce::canonicalize(folder)?;
        let path = location(&root)?;
        let text = match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        let local: Local = toml::from_str(&text).map_err(io::Error::other)?;
        if local.root != root {
            return Err(io::Error::other(
                "Wrong project in the local build settings. Check the hooks folder.",
            ));
        }
        local.hooks.check()?;
        Ok(local.hooks)
    }

    fn check(&self) -> io::Result<()> {
        self.before
            .check()
            .and_then(|()| self.after.check())
            .map_err(io::Error::other)
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        self.check()?;
        let root = dunce::canonicalize(folder)?;
        let path = location(&root)?;
        write(
            &path,
            &Local {
                root,
                hooks: self.clone(),
            },
        )
    }
}

fn validate(args: &[String]) -> Result<(), String> {
    let Some(program) = args.first() else {
        return Ok(());
    };
    if !Path::new(program).is_absolute() || args.iter().any(|a| a.contains(['\0', '\r', '\n'])) {
        return Err("Use an absolute program path and single-line arguments.".into());
    }
    if cfg!(windows) && !program.to_ascii_lowercase().ends_with(".exe") {
        return Err("Choose an .exe interpreter and pass the script as an argument.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_programs_and_literal_arguments() {
        let args = vec![
            std::env::current_exe().unwrap().display().to_string(),
            "a b && other".to_owned(),
        ];
        assert_eq!(
            Hooks::parse(&serde_json::to_string(&args).unwrap()).unwrap(),
            Stage::Single(args)
        );
        for bad in ["echo ok", r#"["relative"]"#, r#"["/bin/echo","\u0000"]"#] {
            assert!(Hooks::parse(bad).is_err());
        }
        assert!(Hooks::parse("").unwrap().is_empty());
    }

    #[test]
    fn one_plain_program_is_kept_as_before() {
        let args = vec!["/bin/echo".to_owned()];
        let plain = Program::new(args.clone());
        assert_eq!(Stage::from_programs(Vec::new()), Stage::default());
        let one = Stage::from_programs(vec![plain.clone()]);
        assert_eq!(one, Stage::Single(args));
        let mut slow = plain.clone();
        slow.timeout_seconds = 600;
        let stage = Stage::from_programs(vec![slow.clone()]);
        assert_eq!(stage, Stage::Ordered(vec![slow.clone()]));
        assert_eq!(
            Stage::from_programs(vec![slow, plain]).programs()[0].timeout_seconds,
            600
        );
    }

    #[test]
    fn ordered_programs_round_trip_and_validate_all_entries() {
        let program = std::env::current_exe().unwrap();
        let text = serde_json::json!([
            {"args": [program, "literal $PROJECT"], "cwd": "generated", "timeout_seconds": 5, "on_failure": "continue-stage"},
            {"args": [program, "report"]}
        ]);
        let stage = Hooks::parse(&text.to_string()).unwrap();
        assert_eq!(stage.len(), 2);
        let programs = stage.programs();
        assert_eq!(programs[0].cwd.as_deref(), Some(Path::new("generated")));
        assert_eq!(programs[0].timeout_seconds, 5);
        assert_eq!(programs[0].on_failure, FailurePolicy::ContinueStage);
        assert_eq!(programs[1].timeout_seconds, 120);
        assert_eq!(programs[1].on_failure, FailurePolicy::Stop);
        let hooks = Hooks {
            before: stage,
            after: Stage::default(),
        };
        let saved = toml::to_string(&hooks).unwrap();
        assert_eq!(toml::from_str::<Hooks>(&saved).unwrap(), hooks);
        for invalid in [
            serde_json::json!([{"args": []}]),
            serde_json::json!([{"args": ["relative"]}]),
            serde_json::json!([{"args": [program], "timeout_seconds": 0}]),
            serde_json::json!([{"args": [program], "cwd": ""}]),
        ] {
            assert!(Hooks::parse(&invalid.to_string()).is_err());
        }
    }
}
