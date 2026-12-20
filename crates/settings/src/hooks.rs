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
    pub before: Vec<String>,
    pub after: Vec<String>,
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
    pub fn parse(text: &str) -> Result<Vec<String>, String> {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let args: Vec<String> = serde_json::from_str(text).map_err(|_| {
            "Use a JSON array with the absolute program path and its arguments.".to_owned()
        })?;
        validate(&args)?;
        Ok(args)
    }

    pub fn load(folder: &Path) -> io::Result<Self> {
        let root = folder.canonicalize()?;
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
        validate(&self.before)
            .and_then(|()| validate(&self.after))
            .map_err(io::Error::other)
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        self.check()?;
        let root = folder.canonicalize()?;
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
            args
        );
        for bad in ["echo ok", r#"["relative"]"#, r#"["/bin/echo","\u0000"]"#] {
            assert!(Hooks::parse(bad).is_err());
        }
        assert!(Hooks::parse("").unwrap().is_empty());
    }
}
