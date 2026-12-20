//! Read literal SDK metadata without importing Python or evaluating project scripts.
use std::{fs::File, io::Read, path::Path};

fn read(path: &Path) -> Option<String> {
    const LIMIT: u64 = 128 * 1024;
    if !path.is_file() {
        return None;
    }
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= LIMIT).then_some(text)
}

fn version(text: &str, keys: [&str; 3], separator: &str) -> Option<String> {
    let field = |key: &str| {
        let mut lines = text.lines().filter_map(|line| {
            let (left, right) = line.trim().split_once(separator)?;
            (left.trim() == key).then_some(right.trim())
        });
        let value = lines.next()?.parse::<u16>().ok()?;
        lines.next().is_none().then_some(value)
    };
    Some(format!(
        "{}.{}.{}",
        field(keys[0])?,
        field(keys[1])?,
        field(keys[2])?
    ))
}

pub(super) fn zephyr(workspace: &Path) -> Option<String> {
    version(
        &read(&workspace.join("zephyr/VERSION"))?,
        ["VERSION_MAJOR", "VERSION_MINOR", "PATCHLEVEL"],
        "=",
    )
}

pub(super) fn idf(root: &Path) -> Option<String> {
    let text = read(&root.join("components/esp_common/include/esp_idf_version.h"))?;
    let fields = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("#define "))
        .collect::<Vec<_>>()
        .join("\n");
    version(
        &fields,
        [
            "ESP_IDF_VERSION_MAJOR",
            "ESP_IDF_VERSION_MINOR",
            "ESP_IDF_VERSION_PATCH",
        ],
        " ",
    )
}

fn supported(text: &str, target: &str) -> Option<bool> {
    let mut definitions = text.lines().enumerate().filter_map(|(i, line)| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "SUPPORTED_TARGETS").then_some((i, value.trim()))
    });
    let (line, value) = definitions.next()?;
    if definitions.next().is_some() || !value.starts_with('[') {
        return None;
    }
    let mut list = String::new();
    for row in std::iter::once(value).chain(text.lines().skip(line + 1)) {
        let row = row.split('#').next()?.trim();
        list.push_str(row);
        if row.contains(']') {
            break;
        }
    }
    let body = list
        .strip_prefix('[')?
        .strip_suffix(']')?
        .trim_end_matches(',');
    let mut found = false;
    for item in body.split(',') {
        let item = item.trim();
        let name = item
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| item.strip_prefix('"')?.strip_suffix('"'))?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        found |= name == target;
    }
    Some(found)
}

pub(super) fn target(root: &Path, target: &str) -> bool {
    root.join("components/soc")
        .join(target)
        .join("include/soc/soc_caps.h")
        .is_file()
        && read(&root.join("tools/idf_py_actions/constants.py")).and_then(|s| supported(&s, target))
            == Some(true)
}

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
                if let Some(text) = read(&path)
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

    #[test]
    fn exact_target_in_stable_list_only() {
        let text = "SUPPORTED_TARGETS = [\n 'esp32c61', # stable\n \"esp32s3\",\n]\nPREVIEW_TARGETS = ['esp32c6']";
        assert_eq!(supported(text, "esp32c61"), Some(true));
        assert_eq!(supported(text, "esp32c6"), Some(false));
        for bad in [
            "SUPPORTED_TARGETS = load()",
            "SUPPORTED_TARGETS = ['esp32'] + extra",
            "SUPPORTED_TARGETS = ['esp32'",
            "SUPPORTED_TARGETS = ['esp32']\nSUPPORTED_TARGETS = []",
        ] {
            assert_eq!(supported(bad, "esp32"), None);
        }
    }

    #[test]
    fn version_and_header_checks_are_offline() {
        let dir = std::env::temp_dir().join(format!("blinkwright-sdk-{}", std::process::id()));
        for path in [
            "zephyr",
            "components/esp_common/include",
            "tools/idf_py_actions",
            "components/soc/esp32/include/soc",
        ] {
            std::fs::create_dir_all(dir.join(path)).unwrap();
        }
        let write = |p: &str, s: &str| std::fs::write(dir.join(p), s).unwrap();
        write(
            "zephyr/VERSION",
            "VERSION_MAJOR = 4\nVERSION_MINOR = 2\nPATCHLEVEL = 1",
        );
        assert_eq!(zephyr(&dir).as_deref(), Some("4.2.1"));
        write(
            "components/esp_common/include/esp_idf_version.h",
            "#define ESP_IDF_VERSION_MAJOR  6\n#define ESP_IDF_VERSION_MINOR  0\n#define ESP_IDF_VERSION_PATCH  2",
        );
        assert_eq!(idf(&dir).as_deref(), Some("6.0.2"));
        write(
            "tools/idf_py_actions/constants.py",
            "SUPPORTED_TARGETS = ['esp32']",
        );
        assert!(!target(&dir, "esp32"));
        write("components/soc/esp32/include/soc/soc_caps.h", "");
        assert!(target(&dir, "esp32"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
