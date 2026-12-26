//! How much flash and RAM a built program takes, by region, file and symbol.
//!
//! The ELF file is the truth for sections and symbols. The linker map next
//! to it adds the size of each region and the file behind each part.
use crate::{
    link_map::{self, Input, LinkMap, MemoryRegion},
    linker,
};
use object::{
    LittleEndian, Object, ObjectSection, ObjectSymbol, SectionFlags, SymbolKind, elf,
    read::elf::{ElfFile32, ProgramHeader as _, SectionHeader as _},
};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Read as _,
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};

const ELF_LIMIT: u64 = 256 * 1024 * 1024;
const MAP_LIMIT: u64 = 16 * 1024 * 1024;
/// From here on, a region counts as nearly full.
const NEARLY_FULL: f64 = 0.9;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub program: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map: Option<PathBuf>,
    /// Why there are no regions and files, or what else to know.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Bytes in the image: code, constants and start values of variables.
    pub flash: u64,
    /// Writable memory that is taken before the program runs, with the space
    /// that the linker keeps for heap and stack.
    pub ram: u64,
    pub regions: Vec<Region>,
    pub sections: Vec<Section>,
    pub files: Vec<File>,
    pub symbols: Vec<Symbol>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Region {
    pub name: String,
    pub origin: u64,
    pub length: u64,
    pub used: u64,
    pub free: u64,
    /// Part of `used` that the linker keeps for heap and stack, or because
    /// another region of the chip has the same memory.
    pub reserved: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Section {
    pub name: String,
    pub address: u64,
    pub size: u64,
    /// Where its content is in the image. `None` if it has none.
    pub load_address: Option<u64>,
    /// The same in the ELF file.
    #[serde(skip)]
    pub(crate) content: Option<Range<usize>>,
    pub ram: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct File {
    /// Short name for people, such as `src/main.c` or `libc.a(printf.o)`.
    pub name: String,
    pub path: String,
    pub flash: u64,
    pub ram: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Function,
    Variable,
    Constant,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Symbol {
    pub name: String,
    pub kind: Kind,
    pub address: u64,
    pub size: u64,
    pub section: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl Region {
    pub fn share(&self) -> f64 {
        self.used as f64 / self.length.max(1) as f64
    }

    pub fn nearly_full(&self) -> bool {
        self.used > self.reserved && self.share() >= NEARLY_FULL
    }

    pub fn percent(&self) -> String {
        let percent = self.share() * 100.;
        if self.used > 0 && percent < 0.1 {
            "< 0.1%".into()
        } else {
            format!("{percent:.1}%")
        }
    }
}

impl Section {
    fn range(&self) -> Range<u64> {
        self.address..self.address + self.size
    }

    fn reserved(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        let kept = ["stack", "heap"].iter().any(|part| name.contains(part));
        self.load_address.is_none() && kept || self.mirror()
    }

    /// ESP-IDF marks addresses that show the memory of another region.
    fn mirror(&self) -> bool {
        self.load_address.is_none() && self.name.ends_with("dummy")
    }
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Function => "Function",
            Self::Variable => "Variable",
            Self::Constant => "Constant",
        }
    }
}

impl Report {
    /// The regions that hold something, for one line of text.
    pub fn summary(&self) -> String {
        let regions: Vec<_> = self
            .regions
            .iter()
            .filter(|region| region.used > 0)
            .map(|region| format!("{} {}", region.name, region.percent()))
            .collect();
        if regions.is_empty() || regions.len() > 4 {
            return format!("Flash {} · RAM {}", bytes(self.flash), bytes(self.ram));
        }
        regions.join(" · ")
    }

    pub fn nearly_full(&self) -> bool {
        self.regions.iter().any(Region::nearly_full)
    }
}

/// A size for people. Exact below 10 KiB, where single bytes matter.
pub fn bytes(size: u64) -> String {
    const KIB: u64 = 1024;
    if size < 10 * KIB && !(size >= KIB && size.is_multiple_of(KIB)) {
        format!("{size} B")
    } else if size >= KIB * KIB && size.is_multiple_of(KIB * KIB) {
        format!("{} MiB", size / KIB / KIB)
    } else if size.is_multiple_of(KIB) {
        format!("{} KiB", size / KIB)
    } else if size < KIB * KIB {
        format!("{:.1} KiB", size as f64 / KIB as f64)
    } else {
        format!("{:.2} MiB", size as f64 / (KIB * KIB) as f64)
    }
}

/// Such as `+1.5 KiB`, `−12 B` or `±0`.
pub fn difference(value: i64) -> String {
    let sign = match value {
        0 => return "±0".into(),
        ..0 => '−',
        _ => '+',
    };
    format!("{sign}{}", bytes(value.unsigned_abs()))
}

/// The report of the program that the project builds.
pub fn for_project(folder: &Path) -> Result<Report, String> {
    let project = crate::Project::load(folder).map_err(|e| storage::explain(&e))?;
    let program = crate::resolve_program(folder, &project)?
        .ok_or("No built program found. Build the project first.")?;
    if !program.is_file() {
        return Err(format!(
            "Cannot find {}. Build the project first.",
            program.display()
        ));
    }
    read(&program)
}

/// The map belongs next to the program, with the same name.
pub fn read(program: &Path) -> Result<Report, String> {
    let data = load(program, ELF_LIMIT)?;
    let mut report = parse(&data).map_err(|e| format!("{}: {e}", program.display()))?;
    report.program = program.to_owned();
    let mut map = program.with_extension("map");
    if !map.is_file() {
        // As the SDK of the Pico names it.
        map.as_mut_os_string().clear();
        map.as_mut_os_string().push(program);
        map.as_mut_os_string().push(".map");
    }
    if map.is_file() {
        let added = load(&map, MAP_LIMIT)
            .map(|data| String::from_utf8_lossy(&data).into_owned())
            .and_then(|text| report.add_map(&text));
        match added {
            Ok(()) => {
                report.map = Some(map);
                if report.regions.is_empty() {
                    report.add_regions_of_script(program);
                }
            }
            Err(why) => report.note = Some(why),
        }
    } else {
        report.note = Some(
            "Regions and files need a linker map next to the program. Add -Wl,-Map to the linker options, or turn the map on in Build options."
                .into(),
        );
    }
    Ok(report)
}

static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""-T([^"]+)"|-T[ \t]*"([^"]+)"|-T[ \t]*((?:\\.|[^ \t"\\])+)"#).unwrap()
});

/// The linker script in the Ninja file that built the program, if there is one.
fn script(program: &Path) -> Option<PathBuf> {
    let mut folders = program.ancestors().skip(1).take(4);
    let build = folders.find(|folder| folder.join("build.ninja").is_file())?;
    let text = load(&build.join("build.ninja"), ELF_LIMIT).ok()?;
    let text = String::from_utf8_lossy(&text);
    let mut scripts = HashSet::new();
    for flags in text.lines().filter(|line| line.contains("LINK_FLAGS")) {
        // Ninja writes a colon and a space of a path with a `$`.
        let flags = flags.replace("$:", ":").replace("$ ", " ");
        for found in SCRIPT.captures_iter(&flags) {
            let path = found.iter().skip(1).flatten().next()?.as_str();
            let path = if cfg!(windows) {
                path.to_owned()
            } else {
                path.replace('\\', "")
            };
            scripts.insert(build.join(path));
        }
    }
    // With several programs it is not clear which script is the right one.
    let script = scripts.iter().next().cloned();
    script.filter(|_| scripts.len() == 1)
}

fn load(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut data))
        .map_err(|e| format!("Cannot read {}. {}", path.display(), storage::explain(&e)))?;
    if data.len() as u64 > limit {
        return Err(format!(
            "{} is larger than {}.",
            path.display(),
            bytes(limit)
        ));
    }
    Ok(data)
}

/// Address and content of each section in the image, as `objcopy` sees them.
/// A segment would also have the unused bytes between its sections.
pub(crate) fn contents(program: &Path) -> Result<Vec<(u64, Vec<u8>)>, String> {
    let data = load(program, ELF_LIMIT)?;
    let report = parse(&data).map_err(|e| format!("{}: {e}", program.display()))?;
    let part = |section: Section| {
        let range = section.content?;
        Some(
            data.get(range)
                .map(|bytes| {
                    (
                        section.load_address.unwrap_or(section.address),
                        bytes.to_vec(),
                    )
                })
                .ok_or_else(|| format!("{} is damaged. Build it again.", program.display())),
        )
    };
    report.sections.into_iter().filter_map(part).collect()
}

fn parse(data: &[u8]) -> Result<Report, String> {
    let file = ElfFile32::<LittleEndian>::parse(data)
        .map_err(|_| "Choose a 32-bit ELF program for a microcontroller.")?;
    let endian = file.endian();
    let segments: Vec<_> = file
        .elf_program_headers()
        .iter()
        .filter(|segment| segment.p_type(endian) == elf::PT_LOAD)
        .map(|segment| {
            let start = u64::from(segment.p_offset(endian));
            let end = start + u64::from(segment.p_filesz(endian));
            (start..end, u64::from(segment.p_paddr(endian)))
        })
        .collect();
    let mut sections = Vec::new();
    let mut names = HashMap::new();
    for section in file.sections() {
        let SectionFlags::Elf { sh_flags, .. } = section.flags() else {
            continue;
        };
        if sh_flags.0 & elf::SHF_ALLOC.0 == 0 || section.size() == 0 {
            continue;
        }
        let header = section.elf_section_header();
        let offset = u64::from(header.sh_offset(endian));
        let load_address = (header.sh_type(endian) != elf::SHT_NOBITS).then(|| {
            segments
                .iter()
                .find(|(range, _)| range.contains(&offset))
                .map_or(section.address(), |(range, address)| {
                    address + offset - range.start
                })
        });
        let entry = Section {
            name: section.name().unwrap_or("?").to_owned(),
            address: section.address(),
            size: section.size(),
            ram: sh_flags.0 & elf::SHF_WRITE.0 != 0
                || load_address.is_none_or(|load| load != section.address()),
            content: load_address.map(|_| offset as usize..(offset + section.size()) as usize),
            load_address,
        };
        names.insert(section.index(), sections.len());
        sections.push(entry);
    }
    if sections.is_empty() {
        return Err("The program has no sections for the chip.".into());
    }
    let mut seen = HashSet::new();
    let mut symbols = Vec::new();
    for symbol in file.symbols() {
        let kind = symbol.kind();
        if symbol.size() == 0 || !matches!(kind, SymbolKind::Text | SymbolKind::Data) {
            continue;
        }
        let Some(section) = symbol.section_index().and_then(|i| names.get(&i)) else {
            continue;
        };
        let section: &Section = &sections[*section];
        // The lowest bit of an Arm function only says that it is Thumb code.
        let thumb = kind == SymbolKind::Text && file.architecture() == object::Architecture::Arm;
        let address = symbol.address() & if thumb { !1 } else { !0 };
        // Other names for the same place take no space of their own.
        if !seen.insert((address, symbol.size())) {
            continue;
        }
        symbols.push(Symbol {
            name: symbol.name().unwrap_or("?").to_owned(),
            kind: match kind {
                SymbolKind::Text => Kind::Function,
                _ if section.ram => Kind::Variable,
                _ => Kind::Constant,
            },
            address,
            size: symbol.size(),
            section: section.name.clone(),
            file: None,
        });
    }
    symbols.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    let sum =
        |used: &dyn Fn(&Section) -> bool| sections.iter().filter(|s| used(s)).map(|s| s.size).sum();
    Ok(Report {
        program: PathBuf::new(),
        map: None,
        note: None,
        flash: sum(&|s| s.load_address.is_some()),
        ram: sum(&|s| s.ram && !s.mirror()),
        regions: Vec::new(),
        files: Vec::new(),
        symbols,
        sections,
    })
}

impl Report {
    fn add_map(&mut self, text: &str) -> Result<(), String> {
        let map = link_map::parse(text)?;
        self.check(&map)?;
        self.regions = map.regions.iter().map(|r| self.region(r)).collect();
        self.add_files(&link_map::inputs(text));
        Ok(())
    }

    /// The map of LLVM's linker has no regions, but the script that made it has.
    fn add_regions_of_script(&mut self, program: &Path) {
        let regions = script(program)
            .and_then(|script| fs::read_to_string(script).ok())
            .and_then(|text| linker::regions(&text).ok())
            .unwrap_or_default();
        let inside = |address: u64, size: u64| {
            regions
                .iter()
                .any(|r| r.origin <= address && address + size <= r.origin + r.length)
        };
        // Another script would give wrong numbers without any sign of it.
        let fits = |s: &Section| {
            inside(s.address, s.size) && s.load_address.is_none_or(|at| inside(at, s.size))
        };
        if regions.is_empty() || !self.sections.iter().all(fits) {
            self.note = Some(
                "The linker map does not name the memory regions, and they could not be read from the linker script. Files and symbols are complete."
                    .into(),
            );
            return;
        }
        let regions = regions.iter().map(|region| MemoryRegion {
            name: region.name.clone(),
            origin: region.origin,
            length: region.length,
            attributes: region.attributes.clone(),
        });
        self.regions = regions.map(|region| self.region(&region)).collect();
    }

    /// An old map would give wrong numbers without any sign of it.
    fn check(&self, map: &LinkMap) -> Result<(), String> {
        let places: HashSet<_> = map
            .sections
            .iter()
            .map(|s| (s.name.as_str(), s.address, s.size))
            .collect();
        let same = |s: &Section| places.contains(&(s.name.as_str(), s.address, s.size));
        if self.sections.iter().all(same) {
            return Ok(());
        }
        Err("The linker map belongs to another build. Build again to see regions and files. If the map is off in Build options, turn it on.".into())
    }

    fn region(&self, region: &MemoryRegion) -> Region {
        let end = region.origin + region.length;
        let inside = |range: Range<u64>| {
            let range = range.start.max(region.origin)..range.end.min(end);
            (range.start < range.end).then_some(range)
        };
        let run = self.sections.iter().filter_map(|s| inside(s.range()));
        let load = self
            .sections
            .iter()
            .filter_map(|s| inside(s.load_address?..s.load_address? + s.size));
        let used = covered(run.chain(load).collect());
        let reserved = self.sections.iter().filter(|s| s.reserved());
        Region {
            name: region.name.clone(),
            origin: region.origin,
            length: region.length,
            used,
            free: region.length - used,
            reserved: covered(reserved.filter_map(|s| inside(s.range())).collect()),
        }
    }

    fn add_files(&mut self, inputs: &[Input]) {
        let sections: HashMap<_, _> = self.sections.iter().map(|s| (s.name.as_str(), s)).collect();
        let mut files: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
        let mut parts: BTreeMap<u64, (u64, &str)> = BTreeMap::new();
        let mut total = (0, 0);
        for input in inputs {
            let Some(section) = sections.get(input.output.as_str()) else {
                continue;
            };
            let range = section.range();
            if !range.contains(&input.address) || input.address + input.size > range.end {
                continue;
            }
            let entry = files.entry(&input.file).or_default();
            if section.load_address.is_some() {
                entry.0 += input.size;
                total.0 += input.size;
            }
            if section.ram {
                entry.1 += input.size;
                total.1 += input.size;
            }
            parts.insert(input.address, (input.size, &input.file));
        }
        for symbol in &mut self.symbols {
            symbol.file = parts
                .range(..=symbol.address)
                .next_back()
                .filter(|(start, (size, _))| symbol.address < *start + size)
                .map(|(_, (_, file))| short_name(file));
        }
        self.files = files
            .into_iter()
            .map(|(path, (flash, ram))| File {
                name: short_name(path),
                path: path.into(),
                flash,
                ram,
            })
            .collect();
        // Alignment, reserved space and what the linker makes by itself.
        let (flash, ram) = (
            self.flash.saturating_sub(total.0),
            self.ram.saturating_sub(total.1),
        );
        if flash + ram > 0 {
            self.files.push(File {
                name: "Linker: padding and reserved space".into(),
                path: String::new(),
                flash,
                ram,
            });
        }
        self.files.sort_by(|a, b| {
            let size = |f: &File| f.flash + f.ram;
            size(b).cmp(&size(a)).then_with(|| a.name.cmp(&b.name))
        });
    }
}

/// Bytes in all ranges together. What overlaps counts once.
fn covered(mut ranges: Vec<Range<u64>>) -> u64 {
    ranges.sort_unstable_by_key(|range| range.start);
    let (mut end, mut bytes) = (0, 0);
    for range in ranges {
        bytes += range.end.saturating_sub(range.start.max(end));
        end = end.max(range.end);
    }
    bytes
}

/// `CMakeFiles/firmware.dir/src/main.c.obj` is `src/main.c` for people.
fn short_name(path: &str) -> String {
    let object = |name: &str| {
        let source = name.strip_suffix(".obj").or(name.strip_suffix(".o"));
        let source = source.unwrap_or(name);
        let known = [".c", ".cpp", ".cc", ".cxx", ".s", ".S", ".asm"];
        if known.iter().any(|end| source.ends_with(end)) {
            source.to_owned()
        } else {
            name.to_owned()
        }
    };
    let file = |path: &str| path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
    if path == link_map::INTERNAL {
        return "Merged strings and parts made by the linker".into();
    }
    if path.contains(".ltrans") {
        return "Link-time optimized code".into();
    }
    if let Some((archive, member)) = path.strip_suffix(')').and_then(|p| p.rsplit_once('(')) {
        return format!("{}({})", file(archive), object(member));
    }
    match path.split_once(".dir/") {
        Some((_, source)) if path.contains("CMakeFiles/") => object(source),
        _ => file(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(name: &str, address: u64, size: u64, load: Option<u64>, ram: bool) -> Section {
        Section {
            name: name.into(),
            address,
            size,
            load_address: load,
            content: None,
            ram,
        }
    }

    fn report() -> Report {
        let sections = vec![
            section(".text", 0x0800_0000, 0x100, Some(0x0800_0000), false),
            section(".data", 0x2000_0000, 0x20, Some(0x0800_0100), true),
            section(".bss", 0x2000_0020, 0x40, None, true),
            section(".bw_stack", 0x2000_0f00, 0x100, None, true),
        ];
        Report {
            program: PathBuf::new(),
            map: None,
            note: None,
            flash: 0x120,
            ram: 0x160,
            regions: Vec::new(),
            sections,
            files: Vec::new(),
            symbols: vec![Symbol {
                name: "main".into(),
                kind: Kind::Function,
                address: 0x0800_0010,
                size: 8,
                section: ".text".into(),
                file: None,
            }],
        }
    }

    const MAP: &str = "Memory Configuration\n\nName Origin Length Attributes\nFLASH 0x08000000 0x130 xr\nRAM 0x20000000 0x1000 xrw\n*default* 0x0 0xffffffff\n\nLinker script and memory map\n\n.text 0x08000000 0x100\n *(.text*)\n .text.main\n                0x08000000 0xc0 CMakeFiles/firmware.dir/src/main.c.obj\n                0x08000010                main\n *fill*         0x080000c0 0x10 \n .text          0x080000d0 0x30 /opt/my tools/libc.a(memcpy.o)\n.data 0x20000000 0x20 load address 0x08000100\n .data 0x20000000 0x20 CMakeFiles/firmware.dir/src/main.c.obj\n.bss 0x20000020 0x40\n COMMON 0x20000020 0x40 CMakeFiles/firmware.dir/src/main.c.obj\n.bw_stack 0x20000f00 0x100\n.debug_info 0x0 0x1000\n .debug_info 0x0 0x1000 CMakeFiles/firmware.dir/src/main.c.obj\n";

    #[test]
    fn counts_start_values_in_both_memories() {
        let mut report = report();
        report.add_map(MAP).unwrap();
        let [flash, ram] = &report.regions[..] else {
            panic!("{:?}", report.regions);
        };
        assert_eq!((flash.used, flash.free), (0x120, 0x10));
        assert!(flash.nearly_full() && !ram.nearly_full());
        assert_eq!((ram.used, ram.reserved), (0x160, 0x100));
        let files: Vec<_> = report
            .files
            .iter()
            .map(|f| (f.name.as_str(), f.flash, f.ram))
            .collect();
        assert_eq!(
            files,
            [
                ("src/main.c", 0xe0, 0x60),
                ("Linker: padding and reserved space", 0x10, 0x100),
                ("libc.a(memcpy.o)", 0x30, 0),
            ]
        );
        assert_eq!(report.symbols[0].file.as_deref(), Some("src/main.c"));
        assert_eq!(report.summary(), "FLASH 94.7% · RAM 8.6%");
        let mirror = section(".flash_rodata_dummy", 0, 8, None, true);
        assert!(mirror.reserved() && mirror.mirror());
    }

    #[test]
    fn rejects_the_map_of_another_build() {
        let mut report = report();
        let old = MAP.replace(".bss 0x20000020 0x40", ".bss 0x20000020 0x44");
        assert!(report.add_map(&old).unwrap_err().contains("another build"));
        assert!(report.regions.is_empty() && report.files.is_empty());
        assert_eq!(report.summary(), "Flash 288 B · RAM 352 B");
    }

    #[test]
    fn sizes_and_names_are_short() {
        assert_eq!(bytes(584), "584 B");
        assert_eq!(bytes(1024), "1 KiB");
        assert_eq!(bytes(1025), "1025 B");
        assert_eq!(bytes(262_144), "256 KiB");
        assert_eq!(bytes(20_000), "19.5 KiB");
        assert_eq!(bytes(3 << 20), "3 MiB");
        assert_eq!(
            short_name("/t/cc1.ltrans0.ltrans.o"),
            "Link-time optimized code"
        );
        assert_eq!(short_name("a/libz.a(kernel.c.obj)"), "libz.a(kernel.c)");
        assert_eq!(short_name("linker stubs"), "linker stubs");
    }

    #[test]
    fn finds_the_script_of_the_build() {
        let folder =
            std::env::temp_dir().join(format!("blinkwright-script-{}", std::process::id()));
        fs::create_dir_all(folder.join("out")).unwrap();
        let program = folder.join("out/firmware.elf");
        assert_eq!(script(&program), None);
        for (flags, wanted) in [
            ("-Os -Tchip.ld -nostdlib", Some("chip.ld")),
            ("-T \"my$ chip.ld\"", Some("my chip.ld")),
            ("\"-Tmy$ chip.ld\"", Some("my chip.ld")),
            ("-Ta.ld\n  LINK_FLAGS = -Tb.ld", None),
        ] {
            let text = format!("  FLAGS = -Tno.ld\n  LINK_FLAGS = {flags}\n");
            fs::write(folder.join("build.ninja"), text).unwrap();
            assert_eq!(
                script(&program),
                wanted.map(|name| folder.join(name)),
                "{flags}"
            );
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn explains_other_files() {
        assert!(parse(b"text").unwrap_err().contains("32-bit ELF"));
    }
}
