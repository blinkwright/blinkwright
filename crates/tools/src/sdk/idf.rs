//! ESP-IDF metadata. No Python or C code from the SDK is executed.
use super::{Path, read_sdk_metadata};

pub fn idf_version(root: &Path) -> Option<String> {
    let text = read_sdk_metadata(&root.join("components/esp_common/include/esp_idf_version.h"))?;
    header(&text)
}

/// Accept literal decimal fields only, including headers aligned with tabs.
fn header(text: &str) -> Option<String> {
    let mut fields = [None; 3];
    for line in text.lines() {
        let Some(line) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let mut words = line.split_whitespace();
        if words.next() != Some("define") {
            continue;
        }
        let index = match words.next() {
            Some("ESP_IDF_VERSION_MAJOR") => 0,
            Some("ESP_IDF_VERSION_MINOR") => 1,
            Some("ESP_IDF_VERSION_PATCH") => 2,
            _ => continue,
        };
        let value = words.next()?.parse::<u16>().ok()?;
        if fields[index].replace(value).is_some()
            || words.next().is_some_and(|word| !word.starts_with("//"))
        {
            return None;
        }
    }
    let [major, minor, patch] = fields;
    Some(format!("{}.{}.{}", major?, minor?, patch?))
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
    fn version_header_formats_do_not_require_the_sdk() {
        for (text, expected) in [
            (include_str!("../../tests/fixtures/idf/5.4.h"), "5.4.0"),
            (include_str!("../../tests/fixtures/idf/6.1.h"), "6.1.1"),
        ] {
            assert_eq!(header(text).as_deref(), Some(expected));
            let aligned = text.replace(' ', "\t").replace('\n', " // field\r\n");
            assert_eq!(header(&aligned).as_deref(), Some(expected));
            assert_eq!(header(&text.repeat(2)), None);
            assert_eq!(header(&text.replace("PATCH", "BUILD")), None);
            assert_eq!(header(&text.replace('\n', " + 1\n")), None);
        }
    }
}
