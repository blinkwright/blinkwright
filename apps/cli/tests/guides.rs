//! What the skill, the guides and the page about the commands name must exist.

use std::{
    collections::BTreeSet,
    fs,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::Value;

/// Names in brackets that are no tools.
const PLAIN: [&str; 1] = ["blinkwright"];

fn blinkwright() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_blinkwright"));
    command.env("BLINKWRIGHT_CONFIG", std::env::temp_dir());
    command
}

fn tools() -> BTreeSet<String> {
    let mut server = blinkwright()
        .args(["mcp", "--allow", "modify"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    writeln!(server.stdin.take().unwrap(), "{request}").unwrap();
    let output = server.wait_with_output().unwrap();
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    let tools = answer["result"]["tools"].as_array().unwrap().iter();
    tools
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

fn texts() -> Vec<(&'static str, &'static str)> {
    let guides = assistants::GUIDES.iter();
    let guides = guides.map(|guide| (guide.name, guide.text));
    guides
        .chain([("SKILL.md", assistants::skill::TEXT)])
        .collect()
}

#[test]
fn every_command_of_the_guides_exists() {
    let mut tried = BTreeSet::new();
    for (name, text) in texts() {
        for call in text.split("blinkwright ").skip(1) {
            let call = call.split(['`', '\n', '#', '|', '&']).next().unwrap();
            let mut words = call.split_whitespace().skip_while(|word| *word == "-C");
            let mut words: Vec<_> = words.by_ref().collect();
            words.retain(|word| !word.starts_with(['<', '/', '"']));
            let is_name = |word: &&&str| word.chars().all(|c| c.is_ascii_lowercase() || c == '-');
            let Some(command) = words
                .first()
                .filter(is_name)
                .filter(|w| !w.starts_with('-'))
            else {
                continue;
            };
            let run = |arguments: &[&str]| {
                let output = blinkwright().args(arguments).arg("--help").output();
                let output = output.unwrap();
                (
                    output.status.success(),
                    String::from_utf8_lossy(&output.stdout).into_owned(),
                )
            };
            let (exists, mut help) = run(&[command]);
            // Prose, such as "Blinkwright refuses", begins with a capital.
            assert!(exists, "{name}: there is no command `blinkwright {call}`");
            let second = words.get(1).filter(is_name).filter(|w| !w.starts_with('-'));
            if help.contains("Commands:")
                && let Some(second) = second
            {
                let (exists, more) = run(&[command, second]);
                assert!(exists, "{name}: `blinkwright {call}`");
                help.push_str(&more);
            }
            for option in words.iter().filter(|word| word.starts_with("--")) {
                assert!(
                    help.contains(option.trim_end_matches(['.', ','])),
                    "{name}: `{option}` of `blinkwright {call}` does not exist"
                );
            }
            tried.insert(command.to_string());
        }
    }
    assert!(tried.len() > 25, "{tried:?}");
}

#[test]
fn every_tool_of_the_guides_exists() {
    let tools = tools();
    let mut found = 0;
    for (name, text) in texts() {
        for part in text.split('[').skip(1) {
            let Some((part, _)) = part.split_once(']') else {
                continue;
            };
            for tool in part.split('`').skip(1).step_by(2) {
                assert!(
                    tools.contains(tool) || PLAIN.contains(&tool),
                    "{name}: there is no tool `{tool}`"
                );
                found += 1;
            }
        }
    }
    assert!(found > 40, "{found}");
}

#[test]
fn every_tool_stands_in_the_documents() {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/commands.md");
    let page = fs::read_to_string(page).unwrap();
    let (_, table) = page.split_once("| Tool | Level | Purpose |").unwrap();
    let rows = table.lines().filter_map(|line| line.strip_prefix("| `"));
    let named: BTreeSet<_> = rows
        .filter_map(|row| row.split_once(" | "))
        .flat_map(|(names, _)| names.split(", "))
        .map(|name| name.trim_matches('`').to_owned())
        .collect();
    let missing: Vec<_> = tools().difference(&named).cloned().collect();
    assert!(missing.is_empty(), "docs/commands.md lacks {missing:?}");
    let gone: Vec<_> = named.difference(&tools()).cloned().collect();
    assert!(gone.is_empty(), "docs/commands.md names {gone:?}");
}
