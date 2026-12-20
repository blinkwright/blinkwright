//! Numeric GNU ld MEMORY regions. Never evaluate expressions or rewrite other sections.
use regex::Regex;
use serde::Serialize;
use std::{io::Read, ops::Range, path::Path, sync::LazyLock};

#[derive(Clone, Debug, Serialize)]
pub struct Bank {
    pub chip: &'static str,
    pub origin: u64,
    pub length: u64,
}

impl Bank {
    fn last(&self) -> u64 {
        self.origin + self.length - 1
    }
    fn contains(&self, r: &Region) -> bool {
        r.origin >= self.origin && r.last <= self.last()
    }
}

fn configured_chip(path: &Path) -> Result<String, String> {
    if path.file_name().and_then(|n| n.to_str()) != Some("memory.ld") {
        return Ok(String::new());
    }
    let config = path.with_file_name(crate::FILE_NAME);
    let meta = match config.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => {
            return Err(format!(
                "Check project settings before editing memory ({e})."
            ));
        }
    };
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err("Use a regular blinkwright.toml up to 1 MiB for memory checks.".into());
    }
    let mut text = String::new();
    std::fs::File::open(config)
        .and_then(|f| f.take(1024 * 1024 + 1).read_to_string(&mut text))
        .map_err(|_| "Cannot read blinkwright.toml. Check project settings.")?;
    if text.len() > 1024 * 1024 {
        return Err("Check the size of blinkwright.toml.".into());
    }
    let project: crate::Project =
        toml::from_str(&text).map_err(|_| "Repair blinkwright.toml before editing memory.")?;
    Ok(project.target.chip)
}

pub fn for_file(path: &Path, source: &str) -> Result<Vec<Region>, String> {
    let chip = configured_chip(path)?;
    let mut entries = regions(source)?;
    for region in &mut entries {
        region.bank = crate::templates::bank(&chip, &region.name);
    }
    Ok(entries)
}

#[derive(Clone, Debug, Serialize)]
pub struct Region {
    pub name: String,
    pub attributes: String,
    pub origin: u64,
    pub length: u64,
    pub last: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank: Option<Bank>,
    #[serde(skip)]
    origin_span: Range<usize>,
    #[serde(skip)]
    length_span: Range<usize>,
}

impl Region {
    pub fn limits(&self) -> String {
        let Some(bank) = &self.bank else {
            return "Device limits unknown".into();
        };
        if !bank.contains(self) {
            return format!(
                "Outside {} bank {:#010X}–{:#010X}",
                bank.chip,
                bank.origin,
                bank.last()
            );
        }
        format!(
            "{} · {} KiB · {} bytes before, {} after",
            bank.chip,
            bank.length / 1024,
            self.origin - bank.origin,
            bank.last() - self.last
        )
    }

    pub fn check(&self) -> Result<(), String> {
        if let Some(bank) = &self.bank {
            if !bank.contains(self) {
                return Err(format!(
                    "Keep {} inside {} addresses {:#010X}–{:#010X}. Reduce the length when moving the origin.",
                    self.name,
                    bank.chip,
                    bank.origin,
                    bank.last()
                ));
            }
            if self.name == "RAM" && !(self.last + 1).is_multiple_of(8) {
                return Err(
                    "Align the top of RAM to eight bytes for the initial stack pointer.".into(),
                );
            }
            if self.name == "FLASH" && !self.origin.is_multiple_of(512) {
                return Err("Align FLASH to 512 bytes for the starter vector table.".into());
            }
        }
        Ok(())
    }
}

static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*([A-Za-z_][A-Za-z_0-9.]*)[ \t]*(?:\(([a-zA-Z!]*)\))?[ \t]*:[ \t]*ORIGIN[ \t]*=[ \t]*([0-9A-Za-z]+)[ \t]*,[ \t]*LENGTH[ \t]*=[ \t]*([0-9A-Za-z]+)[ \t]*;?[ \t\r]*$").unwrap()
});
static HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*MEMORY[ \t\r\n]*\{").unwrap());
static MASKED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)/\*.*?\*/|"[^"\r\n\\]*""#).unwrap());
const UNSUPPORTED: &str =
    "Open the source editor for scripts with expressions, includes or nonstandard MEMORY syntax.";

fn number(text: &str) -> Result<u64, String> {
    let s = text.trim();
    let (n, factor) = match s.as_bytes().last() {
        Some(b'k' | b'K') => (&s[..s.len() - 1], 1024),
        Some(b'm' | b'M') => (&s[..s.len() - 1], 1024 * 1024),
        _ => (s, 1),
    };
    let value = if let Some(hex) = n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if n.len() > 1 && n.starts_with('0') {
        None
    } else {
        n.parse::<u64>().ok()
    };
    value
        .and_then(|v| v.checked_mul(factor))
        .ok_or_else(|| "Use decimal bytes, hexadecimal or a size such as 128K.".into())
}

pub fn regions(source: &str) -> Result<Vec<Region>, String> {
    if source.len() > 1024 * 1024 {
        return Err("Open linker scripts larger than 1 MiB as text.".into());
    }
    let mut masked = source.as_bytes().to_vec();
    for span in MASKED.find_iter(source) {
        for c in &mut masked[span.range()] {
            if *c != b'\n' {
                *c = if span.as_str().starts_with('"') {
                    b'?'
                } else {
                    b' '
                };
            }
        }
    }
    let text = std::str::from_utf8(&masked).map_err(|_| UNSUPPORTED)?;
    if text.contains("/*") || text.contains("INCLUDE") || text.contains('"') {
        return Err(UNSUPPORTED.into());
    }
    let mut headers = HEADER.find_iter(text);
    let start = headers.next().ok_or(UNSUPPORTED)?.end();
    if headers.next().is_some() {
        return Err(UNSUPPORTED.into());
    }
    let (body, _) = text[start..].split_once('}').ok_or(UNSUPPORTED)?;
    let mut end = 0;
    let mut regions: Vec<Region> = Vec::new();
    for caps in ENTRY.captures_iter(body) {
        let line = caps.get(0).unwrap();
        if !body[end..line.start()].trim().is_empty() || regions.len() >= 64 {
            return Err(UNSUPPORTED.into());
        }
        end = line.end();
        let name = caps[1].to_owned();
        let origin = number(&caps[3])?;
        let length = number(&caps[4])?;
        let last = origin
            .checked_add(length)
            .filter(|n| *n <= 1 << 32 && length > 0)
            .ok_or_else(|| {
                format!("{name} must fit in the 32-bit address space and have a nonzero length.")
            })?
            - 1;
        if let Some(other) = regions
            .iter()
            .find(|r| r.name == name || (origin <= r.last && r.origin <= last))
        {
            return Err(format!(
                "{name} duplicates or overlaps {}. Review the memory layout.",
                other.name
            ));
        }
        let span = |i| {
            let token = caps.get(i).unwrap();
            start + token.start()..start + token.end()
        };
        regions.push(Region {
            name,
            origin,
            length,
            last,
            bank: None,
            attributes: caps.get(2).map_or("", |m| m.as_str()).into(),
            origin_span: span(3),
            length_span: span(4),
        });
    }
    if regions.is_empty() || !body[end..].trim().is_empty() {
        return Err(UNSUPPORTED.into());
    }
    Ok(regions)
}

/// Produce an editable draft. The caller decides when to save it.
pub fn change(source: &str, name: &str, origin: &str, length: &str) -> Result<String, String> {
    let region = regions(source)?
        .into_iter()
        .find(|r| r.name == name)
        .ok_or("Choose a region from this file.")?;
    let (origin, length) = (origin.trim(), length.trim());
    if !number(origin)?.is_multiple_of(4) || !number(length)?.is_multiple_of(4) {
        return Err("Use a word-aligned origin and a multiple of four bytes.".into());
    }
    let mut draft = source.to_owned();
    draft.replace_range(region.length_span, length);
    draft.replace_range(region.origin_span, origin);
    regions(&draft)?;
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCRIPT: &str = "/* MEMORY { invalid } */\r\nMEMORY\r\n{\r\n FLASH (rx) : ORIGIN = 0x08000000, LENGTH = 512K /* keep */\r\n RAM (rwx) : ORIGIN = 0x20000000, LENGTH = 96K\r\n}\r\nSECTIONS {}";
    #[test]
    fn exact_starter_limits_are_checked_before_writing() {
        let folder = crate::tests::folder("linker-banks");
        let project = crate::create_project(&folder, "test", "stm32f401cc").unwrap();
        let path = project.join("memory.ld");
        let source = std::fs::read_to_string(&path).unwrap();
        let draft = |name, origin, length| {
            crate::preview::linker_draft(&path, &source, name, origin, length)
        };
        for (region, origin, len) in [
            ("FLASH", "0x08004000", "256K"),
            ("FLASH", "0x08000004", "128K"),
            ("RAM", "0x20000000", "65532"),
            ("RAM", "0x20000000", "96K"),
            ("RAM", "0x10000000", "8K"),
        ] {
            assert!(draft(region, origin, len).is_err());
        }
        let smaller = draft("FLASH", "0x08004000", "240K").unwrap();
        let regions = for_file(&path, &smaller).unwrap();
        assert_eq!(regions[0].bank.as_ref().unwrap().length, 256 * 1024);
        assert!(regions[0].limits().contains("16384 bytes before"));
        assert!(smaller.contains("FLASH exceeds device limits"));
        assert_eq!(source, std::fs::read_to_string(&path).unwrap());
        std::fs::write(project.join(crate::FILE_NAME), "[target]\nchip='STM32F401'").unwrap();
        assert!(
            for_file(&path, &source)
                .unwrap()
                .iter()
                .all(|r| r.bank.is_none())
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn memory_patch_preserves_comments_and_checks_the_whole_layout() {
        let draft = change(SCRIPT, "FLASH", "0x08004000", "496K").unwrap();
        assert_eq!(
            draft,
            SCRIPT
                .replace("08000000", "08004000")
                .replace("512K", "496K")
        );
        assert_eq!(regions(&draft).unwrap()[0].last, 0x0807ffff);
        for (addr, len) in [
            ("0x20000000", "8K"),
            ("0xfffffff0", "32"),
            ("0", "0"),
            ("0x20000002", "64"),
            ("0", "01K"),
            ("0", "4K\nX"),
        ] {
            assert!(change(SCRIPT, "FLASH", addr, len).is_err());
        }
        assert!(regions(&SCRIPT.replace("512K", "512K - 8K")).is_err());
        assert!(regions(&format!("{SCRIPT}\nINCLUDE other.ld")).is_err());
    }
}
