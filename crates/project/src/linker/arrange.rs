//! Changes to a memory in the words of the user: put 16 KB aside at the start,
//! give them back, make a region larger. The addresses follow by themselves.
use std::path::Path;

use serde::Serialize;

use super::{Bank, Gap, Region, change_for_file, configured_chip, declare, for_file, known_banks};

/// Vectors of a Cortex-M start at a multiple of this.
const VECTORS: u64 = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Start,
    End,
}

impl Side {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "start" => Ok(Self::Start),
            "end" => Ok(Self::End),
            _ => Err("Choose `start` or `end` for the place of the free part.".into()),
        }
    }
}

/// One memory of the chip, with the regions of the script in it.
#[derive(Clone, Debug, Serialize)]
pub struct Memory {
    pub name: String,
    /// Empty if only the script tells how large the memory is.
    pub chip: String,
    pub origin: u64,
    pub length: u64,
    /// Constants and code, not variables.
    pub is_flash: bool,
    pub regions: Vec<Region>,
    pub gaps: Vec<Gap>,
    /// What the script keeps for both at the end of the region `RAM`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heap_and_stack: Option<(u64, u64)>,
    /// Where the blocks start that can only be erased together. Empty if
    /// nobody told.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<u64>,
}

impl Memory {
    pub fn end(&self) -> u64 {
        self.origin + self.length
    }

    fn holds(&self, region: &Region) -> bool {
        region.origin >= self.origin && region.last < self.end()
    }

    /// The region for the program or its variables, from which others take.
    pub fn main(&self) -> Option<&Region> {
        let own = self.regions.iter().filter(|region| !region.is_reserved());
        own.max_by_key(|region| region.length)
    }

    /// The smallest size of whole blocks that has room for `size`. `None` if it
    /// fits already, or if nobody knows the blocks.
    pub fn whole_blocks(&self, size: u64, side: Side) -> Option<u64> {
        let ends = self.blocks.iter().copied().chain([self.end()]);
        let sizes = ends.map(|place| match side {
            Side::Start => place - self.origin,
            Side::End => self.end() - place,
        });
        let best = sizes.filter(|whole| *whole >= size && *whole > 0).min();
        best.filter(|best| *best != size && !self.blocks.is_empty())
    }

    /// How much can be put aside beside a region.
    pub fn room_beside(&self, name: &str) -> u64 {
        let (start, end) = free_around(self, find(self, name));
        (end - start).saturating_sub(VECTORS)
    }

    /// How large [`resize`] can make a region.
    pub fn room_for(&self, name: &str) -> u64 {
        let region = find(self, name);
        match neighbour(self, region).filter(|_| region.is_reserved()) {
            Some((other, _)) => region.length + other.length - VECTORS.min(other.length),
            None => free_around(self, region).1 - region.origin,
        }
    }

    /// Sizes that are worth a button.
    pub fn sizes(&self, side: Side) -> Vec<u64> {
        let usual = [1u64, 2, 4, 8, 16, 32, 64, 128, 256].map(|kib| kib * 1024);
        let fits = |size: &u64| *size <= self.length / 2;
        let mut sizes: Vec<_> = usual.into_iter().filter(fits).collect();
        if !self.blocks.is_empty() {
            let whole = |size: &u64| self.whole_blocks(*size, side).unwrap_or(*size);
            sizes = sizes.iter().map(whole).filter(fits).collect();
            sizes.dedup();
        }
        let first = sizes.len().saturating_sub(6);
        sizes.split_off(first)
    }
}

impl Region {
    /// The linker puts nothing there by itself.
    pub fn is_reserved(&self) -> bool {
        self.attributes.starts_with('!')
    }
}

/// Bytes as people write them: `16K`, `16 KB`, `1.5 MB`, `16384` or `0x4000`.
pub fn size(text: &str) -> Result<u64, String> {
    let small = text.trim().to_ascii_lowercase().replace("ib", "b");
    let small = small.strip_suffix("bytes").unwrap_or(&small).trim_end();
    let number = small.strip_suffix('b').filter(|_| !small.starts_with("0x"));
    let number = number.unwrap_or(small).trim();
    let (number, factor) = match number.chars().last() {
        Some('k') => (&number[..number.len() - 1], 1024),
        Some('m') => (&number[..number.len() - 1], 1024 * 1024),
        _ => (number, 1),
    };
    let number = number.trim();
    let whole = match number.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => number.parse().ok(),
    };
    let bytes = whole.and_then(|whole| whole.checked_mul(factor));
    let part = || {
        let bytes = number.parse::<f64>().ok()? * factor as f64;
        let is_plain = number.bytes().all(|c| c.is_ascii_digit() || c == b'.');
        (is_plain && bytes.fract() == 0.0 && bytes < 1e12).then_some(bytes as u64)
    };
    bytes
        .or_else(part)
        .ok_or_else(|| "Write a size such as 16 KB, 512 or 0x4000.".into())
}

/// As the script and people write it: `16 KB`, or bytes if it is not even.
pub fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    match bytes {
        0 => "0".into(),
        _ if bytes.is_multiple_of(MIB) => format!("{} MB", bytes / MIB),
        _ if bytes.is_multiple_of(1024) => format!("{} KB", bytes / 1024),
        _ if bytes > 1024 && bytes.is_multiple_of(128) => {
            format!("{} KB", bytes as f64 / 1024.0)
        }
        _ => format!("{bytes} bytes"),
    }
}

fn written(bytes: u64) -> String {
    match bytes.is_multiple_of(1024) {
        true => format!("{}K", bytes / 1024),
        false => bytes.to_string(),
    }
}

/// Blocks that ST's reference manuals describe. Other chips are not guessed.
fn blocks(chip: &str, bank: &Bank) -> Vec<u64> {
    const KIB: u64 = 1024;
    let chip = chip.to_ascii_uppercase();
    let is_one = |names: &[&str]| names.iter().any(|name| chip.starts_with(name));
    if bank.name != "FLASH" {
        return Vec::new();
    }
    let sizes: Vec<u64> = if is_one(&["STM32F4", "STM32F2"]) {
        let bank = [16, 16, 16, 16, 64, 128, 128, 128, 128, 128, 128, 128];
        bank.repeat(2)
    } else if is_one(&["STM32F031", "STM32F042", "STM32F051"]) {
        vec![1; 64]
    } else {
        return Vec::new();
    };
    let mut places = Vec::new();
    let mut next = bank.origin;
    for size in sizes {
        if next >= bank.origin + bank.length {
            break;
        }
        places.push(next);
        next += size * KIB;
    }
    places
}

/// The memories of the chip. Of a chip that nobody has described, each group of
/// regions close to each other counts as one, as large as the script says.
pub fn memories(path: &Path, source: &str) -> Result<Vec<Memory>, String> {
    let chip = configured_chip(path)?;
    let banks = known_banks(path)?;
    let mut regions = for_file(path, source)?;
    regions.sort_by_key(|region| region.origin);
    let mut memories: Vec<Memory> = banks
        .iter()
        .map(|bank| Memory {
            name: bank.name.into(),
            chip: chip.clone(),
            origin: bank.origin,
            length: bank.length,
            is_flash: bank.name == "FLASH",
            regions: Vec::new(),
            gaps: Vec::new(),
            heap_and_stack: None,
            blocks: blocks(&chip, bank),
        })
        .collect();
    for region in regions {
        if let Some(memory) = memories.iter_mut().find(|memory| memory.holds(&region)) {
            memory.regions.push(region);
            continue;
        }
        let near = memories
            .iter_mut()
            .find(|memory| memory.chip.is_empty() && memory.origin >> 24 == region.origin >> 24);
        match near {
            Some(memory) => {
                memory.length = region.last + 1 - memory.origin;
                memory.regions.push(region);
            }
            None => memories.push(Memory {
                name: String::new(),
                chip: String::new(),
                origin: region.origin,
                length: region.length,
                is_flash: false,
                regions: vec![region],
                gaps: Vec::new(),
                heap_and_stack: None,
                blocks: Vec::new(),
            }),
        }
    }
    let sizes = super::ram::sizes(source).ok().flatten();
    for memory in &mut memories {
        complete(memory);
        if memory.regions.iter().any(|region| region.name == "RAM") {
            memory.heap_and_stack = sizes;
        }
    }
    Ok(memories)
}

fn complete(memory: &mut Memory) {
    if memory.chip.is_empty()
        && let Some(main) = memory.main().cloned()
    {
        memory.is_flash = !main.attributes.contains('w');
        memory.name = main.name;
    }
    let mut next = memory.origin;
    for region in &memory.regions {
        if next < region.origin {
            memory.gaps.push(Gap {
                origin: next,
                length: region.origin - next,
            });
        }
        next = region.last + 1;
    }
    if next < memory.end() {
        memory.gaps.push(Gap {
            origin: next,
            length: memory.end() - next,
        });
    }
}

/// The memory with this region.
pub fn memory_of(path: &Path, source: &str, region: &str) -> Result<Memory, String> {
    let mut all = memories(path, source)?.into_iter();
    all.find(|memory| memory.regions.iter().any(|one| one.name == region))
        .ok_or_else(|| format!("This script has no region {region}."))
}

fn find<'a>(memory: &'a Memory, name: &str) -> &'a Region {
    let region = memory.regions.iter().find(|region| region.name == name);
    region.expect("a region of this memory")
}

/// Moves the borders of a region. `end` is behind its last byte.
fn borders(path: &Path, source: &str, name: &str, start: u64, end: u64) -> Result<String, String> {
    let length = written(end - start);
    change_for_file(path, source, name, &format!("{start:#010X}"), &length)
}

/// Takes `size` bytes from the start or the end of `region`, where the linker
/// then puts nothing. Free space beside the region is used first.
pub fn set_aside(
    path: &Path,
    source: &str,
    region: &str,
    name: &str,
    size: u64,
    side: Side,
) -> Result<String, String> {
    let memory = memory_of(path, source, region)?;
    let own = find(&memory, region);
    if own.is_reserved() {
        return Err(format!("{region} is kept free itself. Resize it instead."));
    }
    let (start, end) = free_around(&memory, own);
    let most = memory.room_beside(region);
    let step = if memory.is_flash { 4 } else { 8 };
    if size == 0 || !size.is_multiple_of(step) {
        return Err(format!("Use a size that is a multiple of {step} bytes."));
    }
    if size > most {
        return Err(format!(
            "At most {} fit here, or nothing is left for {region}.",
            size_text(most - most % 1024)
        ));
    }
    let (place, left, right) = match side {
        Side::Start => {
            let after = start + size;
            let align = if memory.is_flash { VECTORS } else { 8 };
            let after = after.next_multiple_of(align).max(own.origin);
            (start, after, own.last + 1)
        }
        Side::End => (end - size, own.origin, (own.last + 1).min(end - size)),
    };
    if left >= right {
        return Err(format!("Nothing would be left for {region}. Use less."));
    }
    let smaller = if (left, right) == (own.origin, own.last + 1) {
        source.to_owned()
    } else {
        borders(path, source, region, left, right)?
    };
    let place = format!("{place:#010X}");
    declare(path, &smaller, name, &place, &size.to_string(), "!a")
}

/// The region together with the free space on both sides.
fn free_around(memory: &Memory, region: &Region) -> (u64, u64) {
    let others = memory.regions.iter().filter(|one| one.name != region.name);
    let (before, after): (Vec<_>, Vec<_>) = others.partition(|one| one.origin < region.origin);
    let start = before.iter().map(|one| one.last + 1).max();
    let end = after.iter().map(|one| one.origin).min();
    (start.unwrap_or(memory.origin), end.unwrap_or(memory.end()))
}

/// The region of the program that touches a reserved one, and whether it lies
/// before it.
fn neighbour<'a>(memory: &'a Memory, region: &Region) -> Option<(&'a Region, bool)> {
    let own = memory.regions.iter().filter(|one| !one.is_reserved());
    let mut touching: Vec<_> = own
        .filter_map(|one| match one {
            one if one.last + 1 == region.origin => Some((one, true)),
            one if region.last + 1 == one.origin => Some((one, false)),
            _ => None,
        })
        .collect();
    touching.sort_by_key(|(one, _)| one.length);
    touching.pop()
}

/// Removes a region that [`set_aside`], `reserve` or `split` has made. Its
/// space goes to the region beside it.
pub fn give_back(path: &Path, source: &str, name: &str) -> Result<String, String> {
    let memory = memory_of(path, source, name)?;
    let region = find(&memory, name);
    let text = without(source, region)?;
    let Some((beside, is_before)) = neighbour(&memory, region) else {
        return Ok(text);
    };
    let (start, end) = match is_before {
        true => (beside.origin, region.last + 1),
        false => (region.origin, beside.last + 1),
    };
    borders(path, &text, &beside.name, start, end)
}

fn without(source: &str, region: &Region) -> Result<String, String> {
    let name = &region.name;
    let kinds = ["Reserved range", "RAM region"].map(|kind| format!("/* {kind} {name}. */"));
    let origin = format!("ORIGIN({name})");
    let mut kept = String::new();
    let mut is_generated = false;
    let mut next = 0;
    for line in source.split_inclusive('\n') {
        let start = next;
        next += line.len();
        let text = line.trim();
        let is_declaration = (start..next).contains(&region.origin_span.start);
        let is_check = text.starts_with("ASSERT(ORIGIN(") && text.contains(&origin);
        if kinds.iter().any(|kind| kind == text) {
            is_generated = true;
            // The empty line before the mark belongs to it.
            for end in ["\r\n\r\n", "\n\n"] {
                if kept.ends_with(end) {
                    kept.truncate(kept.len() - end.len() / 2);
                    break;
                }
            }
        } else if !is_check && !is_declaration {
            kept.push_str(line);
        }
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let is_used = kept.match_indices(name.as_str()).any(|(at, _)| {
        let before = kept[..at].chars().next_back();
        let after = kept[at + name.len()..].chars().next();
        !before.is_some_and(word) && !after.is_some_and(word)
    });
    if !is_generated || is_used {
        return Err(format!(
            "Other lines of the script use {name}. Move what lies there first, or edit the script \
             as text."
        ));
    }
    Ok(kept)
}

/// Gives a region another size. One that is kept free takes the space from the
/// region beside it, or gives it back. Others keep their start.
pub fn resize(path: &Path, source: &str, name: &str, size: u64) -> Result<String, String> {
    let memory = memory_of(path, source, name)?;
    let region = find(&memory, name);
    if size == 0 {
        return Err("Use a size above zero, or give the space back.".into());
    }
    let beside = region.is_reserved().then(|| neighbour(&memory, region));
    let Some((other, is_before)) = beside.flatten() else {
        let most = memory.room_for(name);
        if size > most {
            return Err(format!("{name} has room for at most {}.", size_text(most)));
        }
        return borders(path, source, name, region.origin, region.origin + size);
    };
    if size >= region.length + other.length {
        return Err(format!(
            "Nothing would be left for {}. Use less.",
            other.name
        ));
    }
    let (own, rest) = match is_before {
        true => {
            let border = region.last + 1 - size;
            ((border, region.last + 1), (other.origin, border))
        }
        false => {
            let align = if memory.is_flash { VECTORS } else { 8 };
            let border = (region.origin + size).next_multiple_of(align);
            ((region.origin, border), (border, other.last + 1))
        }
    };
    let mut steps = [(name, own), (other.name.as_str(), rest)];
    if size > region.length {
        // First the one that becomes smaller, so that they never overlap.
        steps.reverse();
    }
    let mut text = source.to_owned();
    for (name, (start, end)) in steps {
        text = borders(path, &text, name, start, end)?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As STM32CubeMX writes it, without most of the sections.
    const CUBE: &str = "ENTRY(Reset_Handler)\n\n/* Specify the memory areas */\nMEMORY\n{\nRAM (xrw)      : ORIGIN = 0x20000000, LENGTH = 96K\nFLASH (rx)      : ORIGIN = 0x8000000, LENGTH = 512K\n}\n\n_estack = ORIGIN(RAM) + LENGTH(RAM);    /* end of RAM */\n_Min_Heap_Size = 0x200;      /* required amount of heap  */\n_Min_Stack_Size = 0x400; /* required amount of stack */\n\nSECTIONS\n{\n  .text : { *(.text) } >FLASH\n  .bss : { *(.bss) } >RAM\n}\n";

    fn cube(chip: &str, test: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let folder = crate::tests::folder(test);
        let file = format!("[target]\nchip = \"{chip}\"\n");
        std::fs::write(folder.join(crate::FILE_NAME), file).unwrap();
        let path = folder.join("STM32F401XX_FLASH.ld");
        (folder, path)
    }

    fn spans(path: &Path, text: &str) -> Vec<(String, u64, u64)> {
        let regions = for_file(path, text).unwrap().into_iter();
        let mut spans: Vec<_> = regions.map(|r| (r.name, r.origin, r.length)).collect();
        spans.sort_by_key(|span| span.1);
        spans
    }

    fn span(name: &str, origin: u64, kib: u64) -> (String, u64, u64) {
        (name.into(), origin, kib * 1024)
    }

    #[test]
    fn makes_room_for_a_bootloader_and_gives_it_back() {
        let (folder, path) = cube("STM32F401RE", "arrange-boot");
        let boot = set_aside(&path, CUBE, "FLASH", "BOOT", 32 * 1024, Side::Start).unwrap();
        assert_eq!(
            spans(&path, &boot)[..2],
            [
                span("BOOT", 0x0800_0000, 32),
                span("FLASH", 0x0800_8000, 480)
            ]
        );
        let both = set_aside(&path, &boot, "FLASH", "CONFIG", 128 * 1024, Side::End).unwrap();
        assert_eq!(
            spans(&path, &both)[1..3],
            [
                span("FLASH", 0x0800_8000, 352),
                span("CONFIG", 0x0806_0000, 128)
            ]
        );
        let less = resize(&path, &both, "BOOT", 16 * 1024).unwrap();
        assert_eq!(spans(&path, &less)[1], span("FLASH", 0x0800_4000, 368));
        let more = resize(&path, &less, "CONFIG", 256 * 1024).unwrap();
        assert_eq!(spans(&path, &more)[1], span("FLASH", 0x0800_4000, 240));
        assert_eq!(spans(&path, &more)[2], span("CONFIG", 0x0804_0000, 256));
        // In any order, and nothing of them stays.
        let one = give_back(&path, &both, "BOOT").unwrap();
        let none = give_back(&path, &one, "CONFIG").unwrap();
        assert_eq!(none, CUBE.replace("0x8000000", "0x08000000"));
        assert!(set_aside(&path, CUBE, "FLASH", "BOOT", 512 * 1024, Side::Start).is_err());
        assert!(give_back(&path, &both, "FLASH").is_err());
        let used = both.replace(">RAM", ">CONFIG");
        assert!(give_back(&path, &used, "CONFIG").is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn works_with_windows_line_ends() {
        let (folder, path) = cube("STM32F401RE", "arrange-lines");
        let source = CUBE.replace('\n', "\r\n");
        let kept = set_aside(&path, &source, "RAM", "KEEP", 1024, Side::End).unwrap();
        assert_eq!(spans(&path, &kept)[1], span("RAM", 0x2000_0000, 95));
        assert!(!kept.replace("\r\n", "").contains('\n'));
        assert_eq!(give_back(&path, &kept, "KEEP").unwrap(), source);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn free_space_is_used_first() {
        let (folder, path) = cube("STM32F401RE", "arrange-free");
        let small = resize(&path, CUBE, "FLASH", 256 * 1024).unwrap();
        let memory = memory_of(&path, &small, "FLASH").unwrap();
        assert_eq!(memory.gaps[0].length, 256 * 1024);
        assert_eq!(memory.room_for("FLASH"), 512 * 1024);
        assert_eq!(memory.room_beside("FLASH"), 512 * 1024 - 512);
        let ram = memory_of(&path, &small, "RAM").unwrap();
        assert_eq!(ram.heap_and_stack, Some((512, 1024)));
        let config = set_aside(&path, &small, "FLASH", "CONFIG", 128 * 1024, Side::End).unwrap();
        assert_eq!(spans(&path, &config)[0], span("FLASH", 0x0800_0000, 256));
        let error = resize(&path, &config, "FLASH", 1024 * 1024).unwrap_err();
        assert!(error.contains("384 KB"), "{error}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_chip_that_nobody_described_has_the_memory_of_its_script() {
        let (folder, path) = cube("STM32G474RE", "arrange-unknown");
        let all = memories(&path, CUBE).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].is_flash, all[1].is_flash), (true, false));
        assert!(
            all.iter()
                .all(|one| one.chip.is_empty() && one.blocks.is_empty())
        );
        let boot = set_aside(&path, CUBE, "FLASH", "BOOT", 16 * 1024, Side::Start).unwrap();
        let memory = memory_of(&path, &boot, "BOOT").unwrap();
        assert_eq!((&*memory.name, memory.length), ("FLASH", 512 * 1024));
        assert!(!boot.contains("device limits"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn knows_what_is_erased_together() {
        let (folder, path) = cube("STM32F401RE", "arrange-blocks");
        let memory = memory_of(&path, CUBE, "FLASH").unwrap();
        assert_eq!(memory.blocks.len(), 8);
        assert_eq!(memory.whole_blocks(20 * 1024, Side::Start), Some(32 * 1024));
        assert_eq!(memory.whole_blocks(32 * 1024, Side::Start), None);
        assert_eq!(memory.whole_blocks(4 * 1024, Side::End), Some(128 * 1024));
        assert_eq!(memory.sizes(Side::End), [128 * 1024, 256 * 1024]);
        assert_eq!(memory.sizes(Side::Start)[..2], [16 * 1024, 32 * 1024]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn reads_sizes_as_people_write_them() {
        for (text, bytes) in [
            ("16K", 16384),
            ("16 kb", 16384),
            ("16 KiB", 16384),
            ("1.5 KB", 1536),
            ("1 MB", 1 << 20),
            ("512", 512),
            ("512 bytes", 512),
            ("0x4000", 0x4000),
            ("0x1B", 0x1B),
            ("-4", 0),
            ("", 0),
            ("1e3", 0),
        ] {
            assert_eq!(size(text).unwrap_or(0), bytes, "{text}");
        }
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(100), "100 bytes");
        assert_eq!(size(&size_text(96 * 1024)), Ok(96 * 1024));
    }
}
