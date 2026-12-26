//! Maps of GNU ld and of LLVM's linker, including separate execution and load addresses.
use serde::Serialize;
use std::collections::BTreeMap;

const LIMIT: usize = 16 * 1024 * 1024;
const MAX_REGIONS: usize = 128;
const MAX_SECTIONS: usize = 1900;
const ADDRESS_SPACE: u64 = 1 << 32;
const UNSUPPORTED: &str =
    "Choose a GNU ld map with its Memory Configuration and Linker script and memory map tables.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MemoryRegion {
    pub name: String,
    pub origin: u64,
    pub length: u64,
    pub attributes: String,
}

impl MemoryRegion {
    pub fn label(&self) -> String {
        format!(
            "{} ({}) {:#010X} · {} bytes",
            self.name, self.attributes, self.origin, self.length
        )
    }

    fn contains(&self, address: u64, size: u64) -> bool {
        size > 0 && address >= self.origin && address + size <= self.origin + self.length
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OutputSection {
    pub name: String,
    pub address: u64,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_address: Option<u64>,
    /// Containment may match more than one alias or overlapping region.
    pub run_regions: Vec<String>,
    pub load_regions: Vec<String>,
}

/// Parts of the RAM that no copy in the flash fills.
const WITHOUT_CONTENT: [&str; 6] = ["bss", "noinit", "heap", "stack", "Heap", "Stack"];

impl OutputSection {
    /// Notes for the debugger and the linker, which never come into the chip.
    pub fn is_metadata(&self) -> bool {
        metadata(&self.name)
    }

    /// The memory with its first values, if that is another one. GNU ld also
    /// prints one for parts that have no values, so those go by their name.
    pub fn copied_from(&self) -> Option<&str> {
        let is_empty = WITHOUT_CONTENT.iter().any(|word| self.name.contains(word));
        let home = self.load_regions.first()?;
        (!is_empty && !self.run_regions.contains(home)).then_some(home)
    }

    pub fn label(&self) -> String {
        let mut line = format!(
            "{} · {:#010X} · {} bytes",
            self.name, self.address, self.size
        );
        if !self.run_regions.is_empty() {
            line.push_str(&format!(" · {}", self.run_regions.join(" / ")));
        }
        if let Some(address) = self.load_address {
            line.push_str(&format!(" · load {address:#010X}"));
            if !self.load_regions.is_empty() {
                line.push_str(&format!(" · {}", self.load_regions.join(" / ")));
            }
        }
        line
    }
}

/// Coverage of execution addresses only. GNU ld can also print load addresses
/// for NOLOAD sections, so adding load ranges would overstate image size.
#[derive(Clone, Debug, Serialize)]
pub struct RegionUsage {
    #[serde(flatten)]
    pub region: MemoryRegion,
    pub run_bytes: u64,
    pub uncovered_bytes: u64,
    pub overlapping_run_ranges: bool,
    pub heap_bytes: u64,
    pub stack_bytes: u64,
    pub combined_heap_stack_bytes: u64,
}

impl RegionUsage {
    pub fn new(region: MemoryRegion, sections: &[OutputSection]) -> Self {
        let mut spans = Vec::new();
        for section in sections {
            if region.contains(section.address, section.size) && !metadata(&section.name) {
                spans.push((
                    section.address,
                    section.address + section.size,
                    section.name.as_str(),
                ));
            }
        }
        spans.sort_unstable();
        let coverage = |names: &[&str]| {
            let mut end = region.origin;
            let mut bytes = 0;
            let mut overlap = false;
            for &(start, stop, name) in &spans {
                if !names.is_empty() && !names.contains(&name) {
                    continue;
                }
                overlap |= start < end;
                bytes += stop.saturating_sub(end.max(start));
                end = end.max(stop);
            }
            (bytes, overlap)
        };
        let (run_bytes, overlapping_run_ranges) = coverage(&[]);
        Self {
            run_bytes,
            uncovered_bytes: region.length - run_bytes,
            overlapping_run_ranges,
            heap_bytes: coverage(&[".bw_heap", ".heap", ".Heap"]).0,
            stack_bytes: coverage(&[".bw_stack", ".stack", ".Stack", ".stack_dummy"]).0,
            combined_heap_stack_bytes: coverage(&["._user_heap_stack"]).0,
            region,
        }
    }

    pub fn label(&self) -> String {
        let mut label = format!(
            "{} · {} bytes mapped · {} uncovered",
            self.region.label(),
            self.run_bytes,
            self.uncovered_bytes
        );
        for (name, size) in [
            ("Heap", self.heap_bytes),
            ("Stack", self.stack_bytes),
            ("Heap + stack (combined)", self.combined_heap_stack_bytes),
        ] {
            if size > 0 {
                label.push_str(&format!("\n{name} · {size} bytes"));
            }
        }
        if self.overlapping_run_ranges {
            label.push_str("\nOverlapping execution ranges counted once. Review overlays.");
        }
        label
    }
}

#[derive(Debug)]
pub struct LinkMap {
    pub regions: Vec<MemoryRegion>,
    pub sections: Vec<OutputSection>,
}

fn hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}

fn range(address: u64, size: u64) -> Result<(), String> {
    if address >= ADDRESS_SPACE
        || address
            .checked_add(size)
            .is_none_or(|end| end > ADDRESS_SPACE)
    {
        return Err("The map contains a range outside the 32-bit address space.".into());
    }
    Ok(())
}

fn region(line: &str) -> Result<Option<MemoryRegion>, String> {
    let fields: Vec<_> = line.split_whitespace().take(5).collect();
    if fields.is_empty() || fields[0] == "*default*" {
        return Ok(None);
    }
    if !(3..=4).contains(&fields.len()) || !section_name(fields[0]) {
        return Err(UNSUPPORTED.into());
    }
    let origin = hex(fields[1]).ok_or(UNSUPPORTED)?;
    let length = hex(fields[2]).ok_or(UNSUPPORTED)?;
    range(origin, length)?;
    Ok(Some(MemoryRegion {
        name: fields[0].into(),
        origin,
        length,
        attributes: fields.get(3).copied().unwrap_or("").into(),
    }))
}

fn metadata(name: &str) -> bool {
    [
        ".debug",
        ".zdebug",
        ".stab",
        ".gnu.debug",
        ".gnu.attributes",
        ".comment",
        ".ARM.attributes",
        ".riscv.attributes",
        ".note.GNU-stack",
        ".symtab",
        ".strtab",
        ".shstrtab",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

fn section(
    name: &str,
    fields: &[&str],
    regions: &[MemoryRegion],
) -> Result<Option<OutputSection>, String> {
    let [address, size, rest @ ..] = fields else {
        return Ok(None);
    };
    if !address.starts_with("0x") || !size.starts_with("0x") {
        return Ok(None);
    }
    let address = hex(address).ok_or(UNSUPPORTED)?;
    let size = hex(size).ok_or(UNSUPPORTED)?;
    range(address, size)?;
    let load_address = match rest {
        ["load", "address", value, ..] => {
            let value = hex(value).ok_or(UNSUPPORTED)?;
            range(value, size)?;
            Some(value)
        }
        ["load", ..] => return Err(UNSUPPORTED.into()),
        _ => None,
    };
    let matching = |address| {
        if metadata(name) {
            Vec::new()
        } else {
            regions
                .iter()
                .filter(|region| region.contains(address, size))
                .map(|region| region.name.clone())
                .collect()
        }
    };
    Ok(Some(OutputSection {
        name: name.into(),
        address,
        size,
        load_address,
        run_regions: matching(address),
        load_regions: load_address.map_or_else(Vec::new, matching),
    }))
}

fn section_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._$-".contains(&c))
}

pub fn parse(source: &str) -> Result<LinkMap, String> {
    if source.len() > LIMIT {
        return Err("Choose a map up to 16 MiB.".into());
    }
    if is_llvm(source) {
        return parse_llvm(source);
    }
    let mut lines = source.lines();
    lines
        .find(|line| line.trim() == "Memory Configuration")
        .ok_or(UNSUPPORTED)?;
    let heading = lines
        .find(|line| !line.trim().is_empty())
        .ok_or(UNSUPPORTED)?;
    if !heading
        .split_whitespace()
        .eq(["Name", "Origin", "Length", "Attributes"])
    {
        return Err(UNSUPPORTED.into());
    }
    let mut regions = Vec::new();
    let mut found_map = false;
    for line in lines.by_ref() {
        if line.trim() == "Linker script and memory map" {
            found_map = true;
            break;
        }
        if let Some(region) = region(line)? {
            if regions.len() == MAX_REGIONS
                || regions.iter().any(|r: &MemoryRegion| r.name == region.name)
            {
                return Err("Too many or duplicate memory regions in the map.".into());
            }
            regions.push(region);
        }
    }
    if !found_map {
        return Err(UNSUPPORTED.into());
    }
    let mut sections = Vec::new();
    let mut lines = lines.peekable();
    while let Some(line) = lines.next() {
        if line.trim() == "Cross Reference Table" {
            break;
        }
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(name) = words.next().filter(|name| section_name(name)) else {
            continue;
        };
        let mut fields: Vec<_> = words.take(6).collect();
        // GNU ld puts the address and size of a long section name on the next line.
        if fields.is_empty()
            && let Some(next) = lines
                .peek()
                .filter(|next| next.starts_with(char::is_whitespace))
            && next.trim_start().starts_with("0x")
        {
            fields = next.split_whitespace().take(6).collect();
        }
        if let Some(section) = section(name, &fields, &regions)? {
            if sections.len() == MAX_SECTIONS {
                return Err("Too many output sections. Open the map as source.".into());
            }
            sections.push(section);
        }
    }
    if sections.is_empty() {
        return Err("No numeric output sections found in the map.".into());
    }
    Ok(LinkMap { regions, sections })
}

/// What LLVM's linker names as the file of merged strings and of its own parts.
pub(crate) const INTERNAL: &str = "<internal>";

fn is_llvm(source: &str) -> bool {
    source.trim_start().starts_with("VMA ")
}

/// A line in the map of LLVM's linker, whose numbers have no `0x`.
struct Line<'a> {
    address: u64,
    load_address: u64,
    size: u64,
    /// 0 for an output section, 1 for an input section, 2 for a symbol.
    level: usize,
    text: &'a str,
}

fn llvm_lines(source: &str) -> impl Iterator<Item = Line<'_>> {
    source.lines().skip(1).filter_map(|line| {
        let mut rest = line;
        let mut number = |radix| {
            let start = rest.trim_start();
            let (word, after) = start.split_once(' ')?;
            rest = after;
            u64::from_str_radix(word, radix).ok()
        };
        let (address, load_address, size) = (number(16)?, number(16)?, number(16)?);
        // The alignment.
        number(10)?;
        let text = rest.trim_start();
        Some(Line {
            address,
            load_address,
            size,
            level: (rest.len() - text.len()) / 8,
            text,
        })
    })
}

/// This map has no regions. They are only in the linker script.
fn parse_llvm(source: &str) -> Result<LinkMap, String> {
    let mut sections = Vec::new();
    for line in llvm_lines(source) {
        // Assignments of the script stand in the same column.
        if line.level != 0 || !section_name(line.text) {
            continue;
        }
        range(line.address, line.size)?;
        range(line.load_address, line.size)?;
        if sections.len() == MAX_SECTIONS {
            return Err("Too many output sections. Open the map as source.".into());
        }
        sections.push(OutputSection {
            name: line.text.into(),
            address: line.address,
            size: line.size,
            load_address: (line.load_address != line.address).then_some(line.load_address),
            run_regions: Vec::new(),
            load_regions: Vec::new(),
        });
    }
    if sections.is_empty() {
        return Err("No numeric output sections found in the map.".into());
    }
    Ok(LinkMap {
        regions: Vec::new(),
        sections,
    })
}

fn llvm_inputs(source: &str) -> Vec<Input> {
    let mut output = "";
    let mut inputs = Vec::new();
    for line in llvm_lines(source) {
        if line.level == 0 && section_name(line.text) {
            output = line.text;
        }
        let file = line.text.rsplit_once(":(").map(|(file, _)| file);
        if let Some(file) = file.filter(|_| line.level == 1 && line.size > 0 && !metadata(output)) {
            inputs.push(Input {
                output: output.into(),
                address: line.address,
                size: line.size,
                file: file.into(),
            });
        }
    }
    inputs
}

/// A part of an output section, and the object file that it comes from.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Input {
    pub output: String,
    pub address: u64,
    pub size: u64,
    pub file: String,
}

/// The input sections with a size. Names of files can have spaces.
pub(crate) fn inputs(source: &str) -> Vec<Input> {
    if is_llvm(source) {
        return llvm_inputs(source);
    }
    let mut lines = source
        .lines()
        .skip_while(|line| line.trim() != "Linker script and memory map")
        .skip(1)
        .take_while(|line| line.trim() != "Cross Reference Table")
        .peekable();
    let mut output = "";
    let mut inputs = Vec::new();
    while let Some(line) = lines.next() {
        if !line.starts_with(' ') {
            if let Some(name) = line.split_whitespace().next() {
                output = name;
            }
            continue;
        }
        // One space, then the name of the section. Patterns and padding have a `*`.
        let content = &line[1..];
        if content.starts_with([' ', '*']) || metadata(output) {
            continue;
        }
        let mut place = content.split_once(' ').map_or("", |(_, place)| place);
        if place.trim().is_empty() {
            // GNU ld puts what follows a long name on the next line.
            place = lines.peek().copied().unwrap_or_default();
        }
        if let Some((address, size, file)) = input(place) {
            inputs.push(Input {
                output: output.into(),
                address,
                size,
                file: file.into(),
            });
        }
    }
    inputs
}

fn input(place: &str) -> Option<(u64, u64, &str)> {
    let (address, rest) = place.trim_start().split_once(' ')?;
    let (size, file) = rest.trim_start().split_once(' ')?;
    let (address, size) = (hex(address)?, hex(size)?);
    range(address, size).ok()?;
    let file = file.trim();
    (size > 0 && !file.is_empty()).then_some((address, size, file))
}

#[derive(Clone, Debug, Serialize)]
pub struct RegionChange {
    pub name: String,
    pub before: Option<MemoryRegion>,
    pub after: Option<MemoryRegion>,
}

impl RegionChange {
    pub fn label(&self) -> String {
        let label = |region: &Option<MemoryRegion>| {
            region
                .as_ref()
                .map_or_else(|| "Absent".into(), MemoryRegion::label)
        };
        format!(
            "Memory region {}\nBefore: {}\nAfter: {}",
            self.name,
            label(&self.before),
            label(&self.after)
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SectionChange {
    pub name: String,
    pub before: Vec<OutputSection>,
    pub after: Vec<OutputSection>,
    pub size_delta: i64,
}

impl SectionChange {
    pub fn label(&self) -> String {
        let label = |sections: &[OutputSection]| {
            if sections.is_empty() {
                "Absent".into()
            } else {
                sections
                    .iter()
                    .map(OutputSection::label)
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        };
        format!(
            "{} ({:+} bytes)\nBefore: {}\nAfter: {}",
            self.name,
            self.size_delta,
            label(&self.before),
            label(&self.after)
        )
    }
}

pub fn compare(before: LinkMap, after: LinkMap) -> (Vec<RegionChange>, Vec<SectionChange>) {
    let mut regions = BTreeMap::new();
    for (side, list) in [before.regions, after.regions].into_iter().enumerate() {
        for region in list {
            let entries: &mut [Option<MemoryRegion>; 2] =
                regions.entry(region.name.clone()).or_default();
            entries[side] = Some(region);
        }
    }
    let changes = regions
        .into_iter()
        .filter_map(|(name, [before, after])| {
            (before != after).then_some(RegionChange {
                name,
                before,
                after,
            })
        })
        .collect();
    let mut sections = BTreeMap::new();
    for (side, list) in [before.sections, after.sections].into_iter().enumerate() {
        for section in list {
            let entries: &mut [Vec<OutputSection>; 2] =
                sections.entry(section.name.clone()).or_default();
            entries[side].push(section);
        }
    }
    let section_changes = sections
        .into_iter()
        .filter_map(|(name, [before, after])| {
            let size = |sections: &[OutputSection]| {
                sections
                    .iter()
                    .map(|section| section.size as i64)
                    .sum::<i64>()
            };
            let size_delta = size(&after) - size(&before);
            (before != after).then_some(SectionChange {
                name,
                before,
                after,
                size_delta,
            })
        })
        .collect();
    (changes, section_changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LLVM_MAP: &str = "     VMA      LMA     Size Align Out     In      Symbol
       0        0        0     1 _top = ORIGIN(RAM)
 8000000  8000000       87     4 .text
 8000000  8000000       80     4         my dir/main (1).o:(.text)
 8000001  8000001       26     1                 inner
 8000080  8000080        7     1         <internal>:(.rodata.str1.1)
20000000  8000088       44     4 .data
20000000  8000088        0     1         . = ALIGN ( 4 )
20000000  8000088       44     4         my dir/main (1).o:(.data)
       0        0       29     1 .comment
       0        0       29     1         <internal>:(.comment)
";
    const MAP: &str = "Memory Configuration\n\nName Origin Length Attributes\nFLASH 0x08000000 0x10000 xr\nRAM 0x20000000 0x1000 xrw\n*default* 0x0 0xffffffff\n\nLinker script and memory map\n\n.text 0x08000000 0x100\n .text.foo 0x08000000 0x100 foo.o\n.long_section_name\n                0x20000000 0x20 load address 0x08000100\n.bss 0x20000020 0x80\n.debug_info 0x0 0x1000\n";

    #[test]
    fn reads_the_map_of_llvm() {
        let map = parse(LLVM_MAP).unwrap();
        assert!(map.regions.is_empty());
        let names: Vec<_> = map.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, [".text", ".data", ".comment"]);
        assert_eq!(map.sections[0].load_address, None);
        assert_eq!(map.sections[1].address, 0x2000_0000);
        assert_eq!(map.sections[1].load_address, Some(0x0800_0088));
        let inputs = inputs(LLVM_MAP);
        assert_eq!(inputs.len(), 3);
        assert_eq!(inputs[0].file, "my dir/main (1).o");
        assert_eq!((inputs[0].address, inputs[0].size), (0x0800_0000, 0x80));
        assert_eq!(inputs[1].file, INTERNAL);
        assert_eq!(inputs[2].output, ".data");
    }

    #[test]
    fn distinguishes_input_sections_load_addresses_and_metadata() {
        let map = parse(MAP).unwrap();
        assert_eq!(map.regions.len(), 2);
        assert_eq!(map.sections.len(), 4);
        let data = &map.sections[1];
        assert_eq!(data.run_regions, ["RAM"]);
        assert_eq!(data.load_address, Some(0x08000100));
        assert_eq!(data.load_regions, ["FLASH"]);
        assert_eq!(data.copied_from(), Some("FLASH"));
        assert_eq!(map.sections[0].copied_from(), None);
        let mut bss = data.clone();
        bss.name = ".bss".into();
        assert_eq!(bss.copied_from(), None);
        assert!(map.sections[3].is_metadata() && !data.is_metadata());
        assert!(
            parse(&MAP.replace("0x80\n.debug_info", "0xffffffffffffffff\n.debug_info")).is_err()
        );
        let zero = MAP.replace("FLASH 0x08000000", "FLASH 0x0");
        let map = parse(&zero).unwrap();
        assert!(map.sections[3].run_regions.is_empty());
        assert!(parse("not a map").is_err());
    }

    #[test]
    fn coverage_counts_overlays_once_and_keeps_combined_reserves_separate() {
        let source = format!(
            "{MAP}.heap 0x200000a0 0x10\n.stack 0x20000f00 0x100\n._user_heap_stack 0x20000100 0x40\n.overlay 0x20000000 0x30\n"
        );
        let map = parse(&source).unwrap();
        let ram = RegionUsage::new(map.regions[1].clone(), &map.sections);
        assert!(ram.overlapping_run_ranges);
        assert_eq!(ram.run_bytes, 0x1f0);
        assert_eq!(ram.uncovered_bytes, 0x1000 - 0x1f0);
        assert_eq!(
            (
                ram.heap_bytes,
                ram.stack_bytes,
                ram.combined_heap_stack_bytes
            ),
            (16, 256, 64)
        );
        let flash = RegionUsage::new(map.regions[0].clone(), &map.sections);
        assert_eq!(flash.run_bytes, 256);
        assert!(!flash.overlapping_run_ranges);
    }

    #[test]
    fn compares_sizes_moved_sections_and_region_changes() {
        let new = MAP
            .replace("0x10000 xr", "0x20000 xr")
            .replace("0x20000020 0x80", "0x20000040 0x90")
            .replace(".text 0x08000000 0x100", ".text 0x08000000 0x120");
        let (regions, changes) = compare(parse(MAP).unwrap(), parse(&new).unwrap());
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].name, "FLASH");
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].name, ".bss");
        assert_eq!(changes[0].size_delta, 16);
        assert_eq!(changes[0].after[0].address, 0x20000040);
        assert_eq!(changes[1].size_delta, 32);
    }
}
