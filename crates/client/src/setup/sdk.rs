//! Read literal SDK metadata without importing Python or evaluating project scripts.
use std::path::Path;

// A literal board identifier is enough for suggestions. Never invoke west during discovery.
fn nordic_id(text: &str) -> Option<&str> {
    let mut ids = text
        .lines()
        .filter_map(|line| line.strip_prefix("identifier:"));
    let id = ids.next()?.trim();
    if ids.next().is_some() || !id.split('/').nth(1)?.starts_with("nrf52") {
        return None;
    }
    let options = project::Creation {
        zephyr_board: id.into(),
        ..Default::default()
    };
    options.validate(project::starter("zephyr").ok()?).ok()?;
    Some(id)
}

pub(super) fn nordic(workspace: &Path) -> Vec<String> {
    let root = workspace.join("zephyr/boards/nordic");
    let Ok(dirs) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut ids = std::collections::BTreeSet::new();
    let mut budget = 512;
    for dir in dirs.take(256).flatten() {
        if !dir.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for entry in entries.take(256).flatten() {
            if budget == 0 || ids.len() >= 128 {
                return ids.into_iter().collect();
            }
            let path = entry.path();
            if path.extension().is_some_and(|s| s == "yaml")
                && entry.file_type().is_ok_and(|t| t.is_file())
            {
                budget -= 1;
                if let Some(text) = tools::read_sdk_metadata(&path)
                    && let Some(id) = nordic_id(&text)
                {
                    ids.insert(id.to_string());
                }
            }
        }
    }
    ids.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_literal_nrf52_board_ids_are_suggested() {
        assert_eq!(
            nordic_id("identifier: nrf52840dongle/nrf52840/bare\nname: ABC"),
            Some("nrf52840dongle/nrf52840/bare")
        );
        for bad in [
            "../bad/nrf52840",
            "dk/nrf52840;echo",
            "dk/nrf5340",
            "dk/nrf52840\nidentifier: other/nrf52840",
            "dk/nrf52840/../test",
        ] {
            assert!(nordic_id(&format!("identifier: {bad}")).is_none());
        }
    }
}
