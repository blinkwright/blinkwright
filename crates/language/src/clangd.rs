//! Finding and starting `clangd` for an embedded project.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use serde_json::json;

use crate::{Client, Event, path_to_uri};

/// Folders that CMake projects, CubeMX and common editors build into.
const BUILD_FOLDERS: &[&str] = &["", "build", "Build", "out", "cmake-build-debug"];
/// Used for files without build information. Cortex-M4 understands the code of
/// smaller cores too.
const FALLBACK_FLAGS: &[&str] = &["--target=arm-none-eabi", "-mcpu=cortex-m4", "-Wall"];

/// How to start clangd for one project folder.
#[derive(Clone, Debug)]
pub struct Clangd {
    pub program: PathBuf,
    pub folder: PathBuf,
    /// The compiler from the settings, if the user has chosen one.
    pub compiler: Option<PathBuf>,
}

impl Clangd {
    pub fn start(&self, on_event: impl Fn(Event) + Send + 'static) -> io::Result<Client> {
        let mut command = Command::new(&self.program);
        command.current_dir(&self.folder).args(self.arguments());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        Client::start(&mut command, self.initialize(), on_event)
    }

    fn arguments(&self) -> Vec<OsString> {
        let mut arguments: Vec<OsString> = [
            "--background-index",
            "--header-insertion=never",
            "--function-arg-placeholders=0",
            "--completion-style=detailed",
            // Without a .clang-format file, formatting must not impose a style.
            "--fallback-style=none",
            "--log=error",
        ]
        .map(Into::into)
        .into();
        if let Some(file) = compile_commands(&self.folder) {
            let mut argument = OsString::from("--compile-commands-dir=");
            argument.push(file.parent().unwrap_or(&self.folder));
            arguments.push(argument);
        }
        // clangd runs the compilers named here to find their headers. A project
        // could name a program of its own, so only installed compilers count.
        let compilers: Vec<String> = tools::compiler_folders(self.compiler.as_deref())
            .iter()
            .filter(|folder| !folder.starts_with(&self.folder))
            .map(|folder| format!("{}/*", folder.display()))
            .collect();
        if !compilers.is_empty() {
            arguments.push(format!("--query-driver={}", compilers.join(",")).into());
        }
        arguments
    }

    /// Tells clangd that a header is C. Without a build it takes all headers for
    /// C++, where the same names mean other things. Returns what to send with
    /// `DidChangeConfiguration`, if this is needed.
    pub fn explain_header(&self, path: &Path) -> Option<serde_json::Value> {
        let is_header = path.extension()? == "h";
        if !is_header || compile_commands(&self.folder).is_some() {
            return None;
        }
        let beside = fs::read_dir(path.parent()?).ok()?.flatten();
        let mut beside = beside.map(|entry| entry.path());
        let is_cpp = |path: PathBuf| {
            let end = path.extension().and_then(|end| end.to_str());
            matches!(end, Some("cpp" | "cc" | "cxx" | "hpp" | "hh"))
        };
        if beside.any(is_cpp) {
            return None;
        }
        let mut command = vec!["clang", "-xc-header"];
        command.extend(FALLBACK_FLAGS);
        let path = path.to_str()?;
        command.push(path);
        Some(json!({
            "compilationDatabaseChanges": {
                path: { "workingDirectory": self.folder, "compilationCommand": command },
            },
        }))
    }

    fn initialize(&self) -> serde_json::Value {
        json!({
            "processId": std::process::id(),
            "clientInfo": {"name": "Blinkwright"},
            "rootUri": path_to_uri(&self.folder),
            "capabilities": {
                // Columns count characters, as in the editor.
                "general": {"positionEncodings": ["utf-32"]},
                "textDocument": {
                    "completion": {
                        "completionItem": {
                            "snippetSupport": false,
                            "documentationFormat": ["markdown", "plaintext"],
                        },
                    },
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                    "publishDiagnostics": {"versionSupport": true},
                    // Otherwise the server wants to change the files itself.
                    "codeAction": {
                        "codeActionLiteralSupport": {
                            "codeActionKind": {"valueSet": ["quickfix"]},
                        },
                    },
                },
            },
            "initializationOptions": {"fallbackFlags": FALLBACK_FLAGS},
        })
    }
}

/// The newest `compile_commands.json` of a project, if it was configured.
pub fn compile_commands(folder: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for name in BUILD_FOLDERS {
        let build = folder.join(name);
        candidates.push(build.join("compile_commands.json"));
        if name.is_empty() {
            continue;
        }
        // CMake presets build into build/Debug and build/Release.
        for entry in fs::read_dir(&build).into_iter().flatten().flatten() {
            candidates.push(entry.path().join("compile_commands.json"));
        }
    }
    let changed =
        |path: &PathBuf| -> Option<SystemTime> { fs::metadata(path).ok()?.modified().ok() };
    candidates
        .into_iter()
        // Of equal files, `max_by_key` keeps the last. The first name must win,
        // because "build" and "Build" can be the same folder.
        .rev()
        .filter(|path| path.is_file())
        .max_by_key(changed)
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    #[test]
    fn finds_the_newest_build_information() {
        let folder = env::temp_dir().join(format!("blinkwright-db-{}", std::process::id()));
        assert_eq!(compile_commands(&folder), None);
        let debug = folder.join("build/Debug");
        fs::create_dir_all(&debug).unwrap();
        let file = debug.join("compile_commands.json");
        fs::write(&file, "[]").unwrap();
        assert_eq!(compile_commands(&folder), Some(file));
        fs::remove_dir_all(folder).unwrap();
    }
}
