//! Numeric GNU ld MEMORY regions and bounded edits to starter sections.
pub mod arrange;
pub mod custom;
pub mod ram;
use regex::Regex;
use serde::Serialize;
use std::{
    io::Read,
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Debug, Serialize)]
pub struct Bank {
    pub name: &'static str,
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

    fn intersects(&self, r: &Region) -> bool {
        r.origin <= self.last() && self.origin <= r.last
    }

    fn summary(&self, regions: &[Region]) -> Option<BankSummary> {
        let mut occupied = Vec::new();
        for region in regions {
            let belongs = region
                .bank
                .as_ref()
                .is_some_and(|bank| bank.name == self.name);
            if self.intersects(region) || belongs {
                if !belongs || !self.contains(region) {
                    // Report the invalid region separately. The available space is uncertain.
                    return None;
                }
                occupied.push(region);
            }
        }
        occupied.sort_by_key(|region| region.origin);
        let mut gaps = Vec::new();
        let mut next = self.origin;
        for region in occupied {
            if next < region.origin {
                gaps.push(Gap {
                    origin: next,
                    length: region.origin - next,
                });
            }
            next = region.last + 1;
        }
        if next <= self.last() {
            gaps.push(Gap {
                origin: next,
                length: self.last() + 1 - next,
            });
        }
        Some(BankSummary {
            bank: self.clone(),
            assigned: self.length - gaps.iter().map(|gap| gap.length).sum::<u64>(),
            gaps,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Gap {
    pub origin: u64,
    pub length: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct BankSummary {
    pub bank: Bank,
    /// Bytes covered by MEMORY regions, independently of linked section sizes.
    pub assigned: u64,
    pub gaps: Vec<Gap>,
}

impl BankSummary {
    pub fn label(&self) -> String {
        let bank = &self.bank;
        let mut text = format!(
            "{} bank {:#010X}–{:#010X} · {} of {} bytes assigned",
            bank.name,
            bank.origin,
            bank.last(),
            self.assigned,
            bank.length
        );
        for gap in &self.gaps {
            text.push_str(&format!(
                "\nUnassigned {:#010X}–{:#010X} · {} bytes",
                gap.origin,
                gap.origin + gap.length - 1,
                gap.length
            ));
        }
        text
    }
}

fn configured_chip(path: &Path) -> Result<String, String> {
    // Scripts of some tools lie in a folder of their own.
    let folders = path.ancestors().skip(1).take(3);
    let mut configs = folders.map(|folder| folder.join(crate::FILE_NAME));
    let Some(config) = configs.find(|config| config.symlink_metadata().is_ok()) else {
        return Ok(String::new());
    };
    let meta = match config.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => {
            return Err(format!(
                "Check the project settings before editing memory. {}",
                storage::explain(&e)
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

fn with_banks(source: &str, banks: &[Bank]) -> Result<Vec<Region>, String> {
    let mut entries = regions(source)?;
    for region in &mut entries {
        region.bank = banks
            .iter()
            .find(|bank| bank.name == region.name)
            .or_else(|| banks.iter().find(|bank| bank.intersects(region)))
            .cloned();
    }
    Ok(entries)
}

fn known_banks(path: &Path) -> Result<Vec<Bank>, String> {
    let chip = configured_chip(path)?;
    Ok(crate::templates::memory_layout(&chip).map_or_else(Vec::new, |layout| layout.banks()))
}

pub fn for_file(path: &Path, source: &str) -> Result<Vec<Region>, String> {
    with_banks(source, &known_banks(path)?)
}

pub fn memory_map(path: &Path, source: &str) -> Result<(Vec<Region>, Vec<BankSummary>), String> {
    let banks = known_banks(path)?;
    let entries = with_banks(source, &banks)?;
    let summaries = banks
        .iter()
        .filter_map(|bank| bank.summary(&entries))
        .collect();
    Ok((entries, summaries))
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
    parse_regions(source).map(|(regions, _)| regions)
}

fn parse_regions(source: &str) -> Result<(Vec<Region>, usize), String> {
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
    Ok((regions, start + body.len()))
}

/// Declare a reserved range in an existing gap and add link-time bounds checks.
pub fn reserve(
    path: &Path,
    source: &str,
    name: &str,
    origin: &str,
    length: &str,
) -> Result<String, String> {
    declare(path, source, name, origin, length, "!a")
}

fn declare(
    path: &Path,
    source: &str,
    name: &str,
    origin: &str,
    length: &str,
    attributes: &str,
) -> Result<String, String> {
    let name = name.trim();
    let mut chars = name.bytes();
    if !chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
        || name.eq_ignore_ascii_case("FLASH")
        || name.eq_ignore_ascii_case("RAM")
    {
        return Err("Choose a distinct region name such as BOOT or CONFIG.".into());
    }
    let (origin, length) = (number(origin)?, number(length)?);
    if !origin.is_multiple_of(4) || !length.is_multiple_of(4) || length == 0 {
        return Err("Use a word-aligned origin and a nonzero multiple of four bytes.".into());
    }
    let (original, close) = parse_regions(source)?;
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let line = source[..close].rfind('\n').map_or(0, |pos| pos + 1);
    let start = if source[line..close].trim().is_empty() {
        line
    } else {
        close
    };
    let prefix = if start == line { "" } else { newline };
    let mut draft = source.to_owned();
    draft.insert_str(
        start,
        &format!("{prefix}    {name} ({attributes}) : ORIGIN = {origin:#010X}, LENGTH = {length}{newline}"),
    );
    let banks = known_banks(path)?;
    let entries = with_banks(&draft, &banks)?;
    for region in &entries {
        region.check()?;
    }
    let reserved = entries
        .iter()
        .find(|region| region.name == name)
        .expect("inserted region");
    if !banks.is_empty() && reserved.bank.is_none() {
        return Err("Choose an unassigned range inside a reviewed device bank.".into());
    }
    if !draft.ends_with('\n') {
        draft.push_str(newline);
    }
    let kind = if attributes == "rw" {
        "RAM region"
    } else {
        "Reserved range"
    };
    draft.push_str(&format!("{newline}/* {kind} {name}. */{newline}"));
    if let Some(bank) = &reserved.bank {
        draft.push_str(&format!(
            "ASSERT(ORIGIN({name}) >= {:#010X} && ORIGIN({name}) + LENGTH({name}) <= {:#010X}, \"{name} exceeds device limits\"){newline}",
            bank.origin,
            bank.origin + bank.length
        ));
    }
    for region in original {
        let other = region.name;
        draft.push_str(&format!(
            "ASSERT(ORIGIN({name}) + LENGTH({name}) <= ORIGIN({other}) || ORIGIN({other}) + LENGTH({other}) <= ORIGIN({name}), \"{name} overlaps {other}\"){newline}"
        ));
    }
    regions(&draft)?;
    Ok(draft)
}

/// The linker script of a project: the one that its CMake files name, or the
/// only one with memory regions.
pub fn script(folder: &Path) -> Option<PathBuf> {
    let files = |folder: &Path, ending: &str| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut files: Vec<_> = entries.map(|entry| entry.path()).collect();
        files.retain(|path| {
            path.extension()
                .is_some_and(|own| own.eq_ignore_ascii_case(ending))
        });
        files.sort();
        files
    };
    let mut scripts = files(folder, "ld");
    for inner in ["linker", "ld", "cmake", "Core"] {
        scripts.extend(files(&folder.join(inner), "ld"));
    }
    scripts.retain(|path| crate::preview::read(path).is_ok_and(|text| regions(&text).is_ok()));
    let mut rules = vec![folder.join("CMakeLists.txt"), folder.join("Makefile")];
    rules.extend(files(&folder.join("cmake"), "cmake"));
    let rules: String = rules
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect();
    let is_named = |path: &&PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        rules.contains(&*name)
    };
    scripts.iter().find(is_named).or(scripts.first()).cloned()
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

pub fn change_for_file(
    path: &Path,
    source: &str,
    name: &str,
    origin: &str,
    length: &str,
) -> Result<String, String> {
    let banks = known_banks(path)?;
    let original = with_banks(source, &banks)?;
    let previous = original
        .iter()
        .find(|r| r.name == name)
        .and_then(|r| r.bank.clone());
    let draft = change(source, name, origin, length)?;
    for mut region in with_banks(&draft, &banks)? {
        if region.name == name
            && previous.is_some()
            && (region.bank.is_none()
                || region.attributes == "!a"
                || region.name.starts_with("RAM"))
        {
            // Moving a mapped region beyond every known bank must not bypass its limits.
            region.bank = previous.clone();
        }
        region.check()?;
        if name == "RAM"
            && region.name == name
            && let Ok(Some((heap, stack))) = ram::sizes(source)
        {
            ram::validate(&region, heap, stack)?;
        }
    }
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
    fn maps_subregions_and_reports_only_unassigned_bank_addresses() {
        let folder = crate::tests::folder("linker-subregions");
        let project = crate::create_project(&folder, "test", "stm32f401cc").unwrap();
        let path = project.join("memory.ld");
        let text = "MEMORY\n{\n FLASH (rx) : ORIGIN = 0x08004000, LENGTH = 232K\n BOOT (rx) : ORIGIN = 0x08000000, LENGTH = 8K /* keep */\n RAM (rwx) : ORIGIN = 0x20000000, LENGTH = 64K\n}\n";
        let (regions, banks) = memory_map(&path, text).unwrap();
        assert_eq!(regions[1].bank.as_ref().unwrap().name, "FLASH");
        assert_eq!(banks.len(), 2);
        assert_eq!(banks[0].assigned, 240 * 1024);
        assert_eq!(banks[0].gaps.len(), 2);
        assert_eq!(banks[0].gaps[0].origin, 0x08002000);
        assert_eq!(banks[0].gaps[0].length, 8 * 1024);
        assert_eq!(banks[0].gaps[1].origin, 0x0803e000);
        assert_eq!(banks[0].gaps[1].length, 8 * 1024);
        assert_eq!(banks[1].assigned, 64 * 1024);
        assert!(banks[1].gaps.is_empty());
        let draft = |origin, len| crate::preview::linker_draft(&path, text, "BOOT", origin, len);
        let moved = draft("0x08002000", "8K").unwrap();
        assert!(moved.contains("0x08002000, LENGTH = 8K /* keep */"));
        for (addr, len) in [
            ("0x08002000", "16K"), // overlaps FLASH
            ("0x0803f000", "8K"),  // crosses bank end
            ("0x10000000", "8K"),  // outside every reviewed bank
        ] {
            assert!(draft(addr, len).is_err());
        }
        let bad = text.replace("0x08000000, LENGTH = 8K", "0x0803f000, LENGTH = 8K");
        let (regions, banks) = memory_map(&path, &bad).unwrap();
        assert!(regions[1].check().is_err());
        assert!(banks.iter().all(|summary| summary.bank.name != "FLASH"));

        // A bank can be completely unassigned. Unreviewed device maps stay unknown.
        let only_ram = "MEMORY\n{\n RAM (rwx) : ORIGIN = 0x20000000, LENGTH = 64K\n}\n";
        let (_, banks) = memory_map(&path, only_ram).unwrap();
        assert_eq!(banks[0].assigned, 0);
        assert_eq!(banks[0].gaps[0].length, 256 * 1024);
        std::fs::write(project.join(crate::FILE_NAME), "[target]\nchip='STM32F401'").unwrap();
        let (regions, banks) = memory_map(&path, text).unwrap();
        assert!(regions.iter().all(|region| region.bank.is_none()));
        assert!(banks.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn declares_reserved_gaps_with_link_time_bounds_and_overlap_checks() {
        let folder = crate::tests::folder("linker-reserve");
        let project = crate::create_project(&folder, "test", "stm32f401cc").unwrap();
        let path = project.join("memory.ld");
        let original = std::fs::read_to_string(&path).unwrap();
        let text = original
            .replacen(
                "ORIGIN = 0x08000000, LENGTH = 256K",
                "ORIGIN = 0x08004000, LENGTH = 240K",
                1,
            )
            .replace('\n', "\r\n");
        let draft = reserve(&path, &text, "BOOT", "0x08000000", "16K").unwrap();
        assert!(draft.contains("BOOT (!a) : ORIGIN = 0x08000000, LENGTH = 16384\r\n"));
        assert!(draft.contains("BOOT exceeds device limits"));
        assert!(draft.contains("BOOT overlaps FLASH"));
        assert!(draft.contains("BOOT overlaps RAM"));
        assert!(draft.contains("FLASH exceeds device limits"));
        let (regions, banks) = memory_map(&path, &draft).unwrap();
        assert_eq!(
            regions
                .iter()
                .find(|region| region.name == "BOOT")
                .unwrap()
                .attributes,
            "!a"
        );
        assert!(banks[0].gaps.is_empty());
        assert!(change_for_file(&path, &draft, "BOOT", "0x20000000", "16K").is_err());
        for (name, origin, length) in [
            ("BOOT", "0x08002000", "16K"),
            ("BOOT", "0x10000000", "8K"),
            ("BOOT", "0x08000002", "8K"),
            ("bad name", "0x08000000", "8K"),
        ] {
            assert!(reserve(&path, &text, name, origin, length).is_err());
        }
        assert!(reserve(&path, &draft, "BOOT", "0x08000000", "16K").is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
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
