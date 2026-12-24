//! Runs a script of ours in the Python of the framework.

use std::{
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use serde::{Serialize, de::DeserializeOwned};

/// Takes the script from the input. As an argument it would be too long for
/// Windows, which allows 32767 letters for all of them.
const START: &str = "import sys; exec(sys.stdin.buffer.read(int(sys.stdin.buffer.readline())))";

/// The script gets the question as JSON on its input, and answers the same way.
pub fn run<T: DeserializeOwned>(
    python: &Path,
    script: &str,
    question: &impl Serialize,
    folder: &Path,
) -> Result<T, String> {
    let question = serde_json::to_vec(question).map_err(|e| e.to_string())?;
    let mut child = Command::new(python)
        // With `-I`, Python does not look at `PYTHONUTF8`.
        .args(["-I", "-X", "utf8", "-c", START])
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", python.display()))?;
    // It is read completely before anything is written back. If the script
    // ends early, its own message tells more.
    if let Some(mut input) = child.stdin.take() {
        let start = format!("{}\n{script}", script.len());
        let all = [start.as_bytes(), &question].concat();
        input.write_all(&all).ok();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_a_long_script() {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let long = format!("import json, sys\n# {}\n", "é".repeat(40_000));
        let script = long
            + "def twice(x):\n    return json.dumps(x * 2)\nprint(twice(json.load(sys.stdin)))\n";
        let folder = std::env::temp_dir();
        let answer: Result<String, _> = run(Path::new(python), &script, &"añ\n", &folder);
        assert_eq!(answer.unwrap(), "añ\nañ\n");
        let broken: Result<String, _> =
            run(Path::new(python), "raise ValueError('why')", &1, &folder);
        assert!(broken.unwrap_err().starts_with("ValueError: why"));
    }
}
