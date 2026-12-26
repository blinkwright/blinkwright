//! What a linker map says, in the order in which people want to know it.

use project::{
    link_map::{OutputSection, RegionChange, RegionUsage, SectionChange},
    preview::Block,
    size::bytes,
};

/// From here on, the next feature may not fit any more.
const NEARLY_FULL: f64 = 0.9;
/// More names than these make no headline.
const MOST_NAMES: usize = 2;

pub(super) fn share(part: u64, whole: u64) -> f64 {
    part as f64 / whole.max(1) as f64
}

pub(super) fn percent(part: u64, whole: u64) -> String {
    let percent = share(part, whole) * 100.;
    match percent {
        _ if part == 0 => "0 %".into(),
        ..1. => "under 1 %".into(),
        _ => format!("{percent:.0} %"),
    }
}

fn reserved(region: &RegionUsage) -> u64 {
    region.heap_bytes + region.stack_bytes + region.combined_heap_stack_bytes
}

pub(super) fn reserves(region: &RegionUsage) -> Option<String> {
    let parts = [
        ("heap", region.heap_bytes),
        ("stack", region.stack_bytes),
        ("heap and stack together", region.combined_heap_stack_bytes),
    ];
    let parts = parts.into_iter().filter(|(_, size)| *size > 0);
    let parts: Vec<_> = parts
        .map(|(name, size)| format!("{} for the {name}", bytes(size)))
        .collect();
    (!parts.is_empty()).then(|| format!("With {}", parts.join(" and ")))
}

pub(super) struct Listing {
    pub regions: Vec<RegionUsage>,
    /// Largest first.
    pub sections: Vec<OutputSection>,
    pub empty: Vec<OutputSection>,
    /// Only in the file on the computer.
    pub metadata: Vec<OutputSection>,
}

impl Listing {
    pub fn new(blocks: Vec<Block>) -> Self {
        let mut this = Self {
            regions: Vec::new(),
            sections: Vec::new(),
            empty: Vec::new(),
            metadata: Vec::new(),
        };
        for block in blocks {
            match block {
                Block::MapRegion(region) => this.regions.push(region),
                Block::MapSection(one) if one.size == 0 => this.empty.push(one),
                Block::MapSection(one) if one.is_metadata() => this.metadata.push(one),
                Block::MapSection(one) => this.sections.push(one),
                _ => {}
            }
        }
        for list in [&mut this.sections, &mut this.metadata] {
            list.sort_by_key(|one| std::cmp::Reverse(one.size));
        }
        this
    }

    /// What is copied from here at the start, beside what lies here for good.
    pub fn copies(&self, region: &str) -> u64 {
        let copied = self.sections.iter();
        let copied = copied.filter(|one| one.copied_from() == Some(region));
        copied.map(|one| one.size).sum()
    }

    /// As the linker counts it, with the first values of variables.
    pub fn used(&self, region: &RegionUsage) -> u64 {
        region.run_bytes + self.copies(&region.region.name)
    }

    /// Heap and stack may fill a memory on purpose.
    pub fn is_nearly_full(&self, region: &RegionUsage) -> bool {
        let fixed = self.used(region).saturating_sub(reserved(region));
        share(fixed, region.region.length) >= NEARLY_FULL
    }

    pub fn fullest(&self) -> Option<&RegionUsage> {
        self.regions.iter().find(|one| self.is_nearly_full(one))
    }

    pub fn headline(&self) -> String {
        if self.regions.is_empty() {
            return "This map does not say how large the memory is".into();
        }
        if let Some(full) = self.fullest() {
            return format!("{} is nearly full", full.region.name);
        }
        let mut used: Vec<_> = self.regions.iter().filter(|r| self.used(r) > 0).collect();
        used.sort_by(|a, b| {
            let share = |one: &RegionUsage| share(self.used(one), one.region.length);
            share(b).total_cmp(&share(a))
        });
        used.truncate(MOST_NAMES);
        // The order of the list below.
        used.sort_by_key(|one| one.region.origin);
        let names = used.iter().map(|one| {
            let percent = percent(self.used(one), one.region.length);
            format!("{percent} of {}", one.region.name)
        });
        let names: Vec<_> = names.collect();
        match names.is_empty() {
            true => "Nothing lies in the memory of the chip".into(),
            false => {
                let word = if names.len() == 1 { "is" } else { "are" };
                sentence(&format!("{} {word} used", names.join(" and ")))
            }
        }
    }

    pub fn detail(&self) -> String {
        self.sections.first().map_or(String::new(), |largest| {
            let size = bytes(largest.size);
            format!("The largest section is {} with {size}.", largest.name)
        })
    }
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

pub(super) fn home(section: &OutputSection) -> String {
    let home = section.run_regions.join(" / ");
    match section.copied_from() {
        Some(from) => format!("{home}, copied from {from}"),
        None => home,
    }
}

pub(super) struct Changes {
    pub regions: Vec<RegionChange>,
    /// What grew most is first, what shrank most is last.
    pub sections: Vec<SectionChange>,
    /// Those of the same size, which only begin elsewhere.
    pub moved: Vec<SectionChange>,
    pub metadata: Vec<SectionChange>,
}

impl Changes {
    pub fn new(blocks: Vec<Block>) -> Self {
        let mut this = Self {
            regions: Vec::new(),
            sections: Vec::new(),
            moved: Vec::new(),
            metadata: Vec::new(),
        };
        for block in blocks {
            match block {
                Block::MapRegionChange(change) => this.regions.push(change),
                Block::MapSectionChange(change) => this.push(change),
                _ => {}
            }
        }
        for list in [&mut this.sections, &mut this.metadata] {
            list.sort_by_key(|one| std::cmp::Reverse(one.size_delta));
        }
        this
    }

    fn push(&mut self, change: SectionChange) {
        let mut all = change.before.iter().chain(&change.after);
        let list = match () {
            () if all.any(OutputSection::is_metadata) => &mut self.metadata,
            () if change.size_delta == 0 => &mut self.moved,
            () => &mut self.sections,
        };
        list.push(change);
    }

    pub fn total(&self) -> i64 {
        self.sections.iter().map(|one| one.size_delta).sum()
    }

    pub fn headline(&self) -> String {
        match self.total() {
            0 if self.sections.is_empty() => "The sections have the same size as before".into(),
            0 => "The sections together have the same size as before".into(),
            total => {
                let size = bytes(total.unsigned_abs());
                let word = if total > 0 { "more" } else { "less" };
                format!("The newer program needs {size} {word} memory")
            }
        }
    }

    pub fn detail(&self) -> String {
        let most = |one: Option<&SectionChange>, word: &str| {
            let one = one?;
            let size = bytes(one.size_delta.unsigned_abs());
            Some(format!("{} {word} most, by {size}.", one.name))
        };
        let grown = self.sections.first().filter(|one| one.size_delta > 0);
        let shrunk = self.sections.last().filter(|one| one.size_delta < 0);
        most(grown, "grew")
            .or_else(|| most(shrunk, "shrank"))
            .unwrap_or_default()
    }
}

/// The change in a word, so that nobody depends on the colour.
pub(super) fn word(change: &SectionChange) -> &'static str {
    let is_filled = |list: &[OutputSection]| list.iter().any(|one| one.size > 0);
    match (is_filled(&change.before), is_filled(&change.after)) {
        (false, true) => "new",
        (true, false) => "gone",
        _ if change.size_delta > 0 => "grew",
        _ if change.size_delta < 0 => "shrank",
        _ => "moved",
    }
}

pub(super) fn total(sections: &[OutputSection]) -> String {
    match sections.iter().map(|one| one.size).sum() {
        0 => "–".into(),
        size => bytes(size),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use project::preview::{blocks, compare_maps};

    use super::*;

    const MAP: &str = "Memory Configuration\n\nName Origin Length Attributes\n\
        FLASH 0x08000000 0x80000 xr\nRAM 0x20000000 0x1000 xrw\n\
        *default* 0x0 0xffffffff\n\nLinker script and memory map\n\n\
        .isr 0x08000000 0x40\n.text 0x08000040 0x208\n.rodata 0x08000248 0x0\n\
        .data 0x20000000 0x20 load address 0x08000248\n\
        .bss 0x20000020 0x80 load address 0x08000268\n.heap 0x200000a0 0xe00\n\
        .debug_info 0x0 0x9000\n.fini 0x08000248 0x0\n";

    fn listing(text: &str) -> Listing {
        Listing::new(blocks(Path::new("a.map"), text).unwrap())
    }

    #[test]
    fn the_largest_come_first_and_empty_ones_apart() {
        let list = listing(MAP);
        let names = |list: &[OutputSection]| -> Vec<String> {
            list.iter().map(|one| one.name.clone()).collect()
        };
        assert_eq!(
            names(&list.sections),
            [".heap", ".text", ".bss", ".isr", ".data"]
        );
        assert_eq!(names(&list.empty), [".rodata", ".fini"]);
        assert_eq!(names(&list.metadata), [".debug_info"]);
        assert_eq!(home(&list.sections[4]), "RAM, copied from FLASH");
        assert_eq!(home(&list.sections[2]), "RAM");
        assert_eq!((list.copies("FLASH"), list.copies("RAM")), (0x20, 0));
        let used: Vec<_> = list.regions.iter().map(|one| list.used(one)).collect();
        assert_eq!(used, [0x268, 0xea0]);
    }

    #[test]
    fn a_heap_that_fills_the_rest_is_no_warning() {
        let list = listing(MAP);
        assert!(list.fullest().is_none());
        assert_eq!(
            list.headline(),
            "Under 1 % of FLASH and 91 % of RAM are used"
        );
        let list = listing(&MAP.replace(".heap", ".more"));
        assert_eq!(list.headline(), "RAM is nearly full");
        assert_eq!(percent(0, 0), "0 %");
        assert_eq!(percent(4096, 4096), "100 %");
    }

    #[test]
    fn what_grew_most_is_named_first() {
        let folder = std::env::temp_dir();
        let after = folder.join(format!("blinkwright-map-{}.map", std::process::id()));
        let new = MAP
            .replace("0x08000040 0x208", "0x08000040 0x308")
            .replace(".isr 0x08000000 0x40", ".isr 0x08000000 0x30")
            .replace("0x20000020 0x80", "0x20000020 0x480")
            .replace("0x200000a0 0xe00", "0x200004a0 0xe00")
            .replace("0x0 0x9000", "0x0 0xa000")
            + ".log 0x08000400 0x8\n";
        std::fs::write(&after, new).unwrap();
        let changes = Changes::new(compare_maps(Path::new("a.map"), MAP, &after).unwrap());
        std::fs::remove_file(after).ok();
        let shown: Vec<_> = changes
            .sections
            .iter()
            .map(|one| (one.name.as_str(), one.size_delta, word(one)))
            .collect();
        assert_eq!(
            shown,
            [
                (".bss", 0x400, "grew"),
                (".text", 0x100, "grew"),
                (".log", 8, "new"),
                (".isr", -16, "shrank"),
            ]
        );
        assert_eq!((changes.moved.len(), changes.metadata.len()), (1, 1));
        assert_eq!(
            changes.headline(),
            "The newer program needs 1272 B more memory"
        );
        assert_eq!(changes.detail(), ".bss grew most, by 1 KiB.");
    }
}
