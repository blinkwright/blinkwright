//! Version control on the command line and for assistants.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write as _,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Place(PathBuf);

impl Drop for Place {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

impl Place {
    fn new() -> Self {
        let folder =
            std::env::temp_dir().join(format!("blinkwright-cli-git-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let settings = "[user]\nname=Test\nemail=test@example.com\n[init]\ndefaultBranch=main\n";
        fs::write(folder.join("settings"), settings).unwrap();
        Self(folder)
    }

    fn start(&self, program: &str, folder: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.0.join(folder))
            .env("BLINKWRIGHT_CONFIG", self.0.join("config"))
            .env("GIT_CONFIG_GLOBAL", self.0.join("settings"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    }

    fn run(&self, folder: &str, arguments: &[&str]) -> Output {
        let mut command = self.start(env!("CARGO_BIN_EXE_blinkwright"), folder);
        command.args(arguments).output().unwrap()
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = self.start("git", "motor").args(arguments).output().unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn json(&self, folder: &str, arguments: &[&str]) -> Value {
        let output = self.run(folder, arguments);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// The answer of a tool, or its error.
    fn tool(&self, level: &str, name: &str, arguments: Value) -> Result<Value, String> {
        let mut process = self
            .start(env!("CARGO_BIN_EXE_blinkwright"), "motor")
            .args(["mcp", "--allow", level])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let call = json!({"id": 1, "jsonrpc": "2.0", "method": "tools/call",
            "params": {"name": name, "arguments": arguments}});
        writeln!(process.stdin.take().unwrap(), "{call}").unwrap();
        let output = process.wait_with_output().unwrap();
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        let Some(text) = reply["result"]["content"][0]["text"].as_str() else {
            return Err(reply["error"]["message"].to_string());
        };
        if reply["result"]["isError"] == true {
            return Err(text.into());
        }
        Ok(serde_json::from_str(text).unwrap())
    }
}

#[test]
fn a_project_from_its_first_commit_to_the_next() {
    let place = Place::new();
    let created = place.json(
        "",
        &["new", "motor", "--board", "emulator", "--git", "--json"],
    );
    assert_eq!(created["git_note"], Value::Null);
    assert_eq!(place.git(&["log", "--format=%s"]), "Start the project");
    assert_eq!(place.git(&["status", "--porcelain"]), "");
    // A second project inside belongs to the same repository.
    let inside = place.json(
        "motor",
        &["new", "inside", "--board", "emulator", "--git", "--json"],
    );
    assert!(inside["git_note"].as_str().unwrap().contains("belongs to"));
    fs::remove_dir_all(place.0.join("motor/inside")).unwrap();

    let write = |name: &str, text: &str| fs::write(place.0.join("motor").join(name), text).unwrap();
    write("notes.txt", "one\ntwo\n");
    write("signing.pem", "-----BEGIN EC PRIVATE KEY-----\nAAAA\n");
    fs::create_dir_all(place.0.join("motor/build")).unwrap();
    write("build/secret.txt", "ignored\n");
    let changes = place.json("motor", &["changes", "--json"]);
    assert_eq!(changes["branch"], "main");
    let names: Vec<_> = changes["files"].as_array().unwrap().iter().collect();
    assert_eq!(names.len(), 2, "{changes}");
    assert_eq!(
        (&names[0]["path"], &names[0]["added"]),
        (&json!("notes.txt"), &json!(2))
    );
    assert_eq!(place.tool("observe", "git_changes", json!({})), Ok(changes));
    let text = place.run("motor", &["changes"]);
    let text = String::from_utf8_lossy(&text.stdout).into_owned();
    assert!(text.starts_with("On main\nN  +2 −0"), "{text}");

    let diff = place.tool("observe", "git_diff", json!({"path": "notes.txt"}));
    assert!(diff.unwrap()["patch"].as_str().unwrap().contains("+two"));
    let hidden = place.tool("observe", "git_diff", json!({"path": "build/secret.txt"}));
    assert!(hidden.unwrap_err().contains("no changes"));

    // Writing needs the highest level.
    let paths = json!({"paths": ["notes.txt"]});
    for level in ["observe", "control"] {
        assert!(place.tool(level, "git_stage", paths.clone()).is_err());
    }
    let message = json!({"message": "Add notes"});
    let early = place.tool("modify", "git_commit", message.clone());
    assert!(early.unwrap_err().contains("Nothing is staged"));
    let key = place.tool("modify", "git_stage", json!({"paths": ["signing.pem"]}));
    assert!(key.unwrap_err().contains("private key"));
    let branch = json!({"name": "notes"});
    place.tool("modify", "git_create_branch", branch).unwrap();
    place.tool("modify", "git_stage", paths).unwrap();
    // Staged by hand, and changed on the disk since.
    place.git(&["add", "signing.pem"]);
    write("signing.pem", "harmless\n");
    let key = place.tool("modify", "git_commit", message.clone());
    assert!(key.unwrap_err().contains("private key"));
    place.git(&["reset", "-q", "signing.pem"]);
    let commit = place.tool("modify", "git_commit", message).unwrap();
    assert_eq!(commit["files"], json!(["notes.txt"]));
    let history = place.tool("observe", "git_history", json!({})).unwrap();
    assert_eq!(history[0]["subject"], "Add notes");
    assert_eq!(history[0]["id"], commit["commit"]);
    assert!(history[0].get("email").is_none());
    assert_eq!(place.git(&["branch", "--show-current"]), "notes");

    // Programs of the repository wait for the user.
    place.git(&["config", "core.sshCommand", "something"]);
    let refused = place.tool("modify", "git_create_branch", json!({"name": "other"}));
    assert!(refused.unwrap_err().contains("Git panel"));
}
