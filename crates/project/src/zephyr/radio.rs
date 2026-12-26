//! Interrupts that go on at a breakpoint, so that the radio stays connected.
//! A J-Link then stops the program with an exception instead of the whole core.

use std::{fs, path::Path};

use super::images::{missing, with_end};
use crate::{Project, System, system};

const NOTE: &str = "# Lets the radio go on at a breakpoint. Only for debugging.";
const OPTIONS: [&str; 2] = [
    "CONFIG_CORTEX_M_DEBUG_MONITOR_HOOK=y",
    "CONFIG_SEGGER_DEBUGMON=y",
];

/// Switches it on or off in the project, together with the options that the
/// program needs for it. Answers with the files that changed.
pub fn keep(folder: &Path, on: bool) -> Result<Vec<String>, String> {
    let is_zephyr = system(folder) == System::Zephyr;
    let mut project = Project::load(folder).map_err(|error| storage::explain(&error))?;
    let mut changed = Vec::new();
    if is_zephyr && change_options(folder, on)? {
        changed.push("prj.conf".to_owned());
    }
    if project.debug.keep_radio != on {
        project.debug.keep_radio = on;
        project
            .save(folder)
            .map_err(|error| storage::explain(&error))?;
        changed.push("blinkwright.toml".to_owned());
    }
    Ok(changed)
}

fn change_options(folder: &Path, on: bool) -> Result<bool, String> {
    let file = folder.join("prj.conf");
    let old = fs::read_to_string(&file).unwrap_or_default();
    let new = if on {
        let missing = missing(&file, &OPTIONS).map_err(|option| {
            format!("prj.conf switches {option} off, but this needs it. Remove that line first")
        })?;
        with_options(&old, &missing)
    } else {
        without_options(&old)
    };
    if new == old {
        return Ok(false);
    }
    storage::replace(&file, new)
        .map_err(|error| format!("Cannot change prj.conf. {}", storage::explain(&error)))?;
    Ok(true)
}

fn with_options(text: &str, missing: &[&str]) -> String {
    if missing.is_empty() {
        return text.to_owned();
    }
    let text = with_end(text.to_owned());
    let gap = if text.is_empty() { "" } else { "\n" };
    format!("{text}{gap}{NOTE}\n{}\n", missing.join("\n"))
}

/// Takes out only what stands below our own note. Lines of the user stay.
fn without_options(text: &str) -> String {
    let Some((before, after)) = text.split_once(NOTE) else {
        return text.to_owned();
    };
    let mut rest = after.trim_start_matches(['\r', '\n']);
    while let Some(option) = OPTIONS.iter().find(|option| rest.starts_with(*option)) {
        rest = rest[option.len()..].trim_start_matches(['\r', '\n']);
    }
    let before = before.strip_suffix("\n\n").map_or(before, |_| {
        // The empty line before the note came with it.
        &before[..before.len() - 1]
    });
    format!("{before}{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    #[test]
    fn the_options_come_and_go_with_the_switch() {
        let folder = folder("radio");
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        fs::write(
            folder.join("CMakeLists.txt"),
            "find_package(Zephyr REQUIRED)\n",
        )
        .unwrap();
        fs::write(folder.join("prj.conf"), "CONFIG_BT=y\n").unwrap();
        assert_eq!(
            keep(&folder, true).unwrap(),
            ["prj.conf", "blinkwright.toml"]
        );
        assert!(read("prj.conf").starts_with("CONFIG_BT=y\n\n# Lets the radio"));
        assert!(read("prj.conf").ends_with("CONFIG_SEGGER_DEBUGMON=y\n"));
        assert!(Project::load(&folder).unwrap().debug.keep_radio);
        assert!(keep(&folder, true).unwrap().is_empty());

        // What was written below stays.
        let text = read("prj.conf") + "CONFIG_LOG=y\n";
        fs::write(folder.join("prj.conf"), text).unwrap();
        keep(&folder, false).unwrap();
        assert_eq!(read("prj.conf"), "CONFIG_BT=y\nCONFIG_LOG=y\n");
        assert!(!Project::load(&folder).unwrap().debug.keep_radio);

        fs::write(folder.join("prj.conf"), "CONFIG_SEGGER_DEBUGMON=n\n").unwrap();
        assert!(keep(&folder, true).unwrap_err().contains("Remove"));
        assert!(!Project::load(&folder).unwrap().debug.keep_radio);
    }
}
