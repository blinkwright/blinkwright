//! Runs a script of ours in the Python of the framework.

use std::{
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use serde::{Serialize, de::DeserializeOwned};

/// The script gets the question as JSON on its input, and answers the same way.
pub fn run<T: DeserializeOwned>(
    python: &Path,
    script: &str,
    question: &impl Serialize,
    folder: &Path,
) -> Result<T, String> {
    let question = serde_json::to_vec(question).map_err(|e| e.to_string())?;
    let mut child = Command::new(python)
        .args(["-I", "-c", script])
        .env("PYTHONUTF8", "1")
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", python.display()))?;
    // It is read completely before anything is written back. If the script
    // ends early, its own message tells more.
    if let Some(mut input) = child.stdin.take() {
        input.write_all(&question).ok();
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        let last = text.lines().rev().find(|line| !line.trim().is_empty());
        return Err(format!(
            "{}. Build the project, then try again",
            last.unwrap_or("Python gave no reason").trim()
        ));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
}
