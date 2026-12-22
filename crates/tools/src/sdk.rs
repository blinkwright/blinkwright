//! Read literal SDK metadata without importing Python or evaluating project scripts.
use std::{fs::File, io::Read, path::Path};

/// Read a small UTF-8 metadata file without evaluating its contents.
pub fn read_sdk_metadata(path: &Path) -> Option<String> {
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

pub fn zephyr_version(workspace: &Path) -> Option<String> {
    version(
        &read_sdk_metadata(&workspace.join("zephyr/VERSION"))?,
        ["VERSION_MAJOR", "VERSION_MINOR", "PATCHLEVEL"],
        "=",
    )
}

pub fn idf_version(root: &Path) -> Option<String> {
    let text = read_sdk_metadata(&root.join("components/esp_common/include/esp_idf_version.h"))?;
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

pub fn idf_stable_target(root: &Path, target: &str) -> bool {
    root.join("components/soc")
        .join(target)
        .join("include/soc/soc_caps.h")
        .is_file()
        && read_sdk_metadata(&root.join("tools/idf_py_actions/constants.py"))
            .and_then(|s| supported(&s, target))
            == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(zephyr_version(&dir).as_deref(), Some("4.2.1"));
        write(
            "components/esp_common/include/esp_idf_version.h",
            "#define ESP_IDF_VERSION_MAJOR  6\n#define ESP_IDF_VERSION_MINOR  0\n#define ESP_IDF_VERSION_PATCH  2",
        );
        assert_eq!(idf_version(&dir).as_deref(), Some("6.0.2"));
        write(
            "tools/idf_py_actions/constants.py",
            "SUPPORTED_TARGETS = ['esp32']",
        );
        assert!(!idf_stable_target(&dir, "esp32"));
        write("components/soc/esp32/include/soc/soc_caps.h", "");
        assert!(idf_stable_target(&dir, "esp32"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
