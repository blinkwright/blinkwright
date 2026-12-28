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

pub fn zephyr_version(workspace: &Path) -> Option<String> {
    let text = read_sdk_metadata(&workspace.join("zephyr/VERSION"))?;
    let field = |key: &str| {
        let mut lines = text.lines().filter_map(|line| {
            let (left, right) = line.trim().split_once('=')?;
            (left.trim() == key).then_some(right.trim())
        });
        let value = lines.next()?.parse::<u16>().ok()?;
        lines.next().is_none().then_some(value)
    };
    Some(format!(
        "{}.{}.{}",
        field("VERSION_MAJOR")?,
        field("VERSION_MINOR")?,
        field("PATCHLEVEL")?
    ))
}

mod idf;
pub use idf::{idf_stable_target, idf_version};

#[cfg(test)]
mod tests {
    use super::*;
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
