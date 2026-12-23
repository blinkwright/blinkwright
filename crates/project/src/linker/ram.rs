//! Reserve space in the starter's RAM without changing startup or the allocator.
use super::{custom, for_file, number, parse_regions};
use regex::Regex;
use std::{ops::Range, path::Path, sync::LazyLock};

const STARTER: &str = include_str!("../../../../firmware/boards/common/memory.ld.in");
const LAYOUT: &str =
    "This script has no sizes for heap and stack that Blinkwright knows. Edit it as text.";

fn block(heap: u64, stack: u64) -> String {
    format!(
        r#"
    .bw_heap (NOLOAD) : ALIGN(8)
    {{
        __bw_heap_start = .;
        . += {heap};
        __bw_heap_end = .;
    }} > RAM
    .bw_stack (_stack_top - {stack}) (NOLOAD) :
    {{
        __bw_stack_limit = .;
        . += {stack};
    }} > RAM
    ASSERT(__bw_heap_end <= __bw_stack_limit, "Static data and heap overlap the stack")
"#
    )
}

// Only replace an intact generated block. Preserve all bytes outside it.
fn existing(text: &str) -> Option<(u64, u64, usize)> {
    let heap = text
        .split_once(". += ")?
        .1
        .split_once(';')?
        .0
        .parse()
        .ok()?;
    let stack = text
        .split_once("(_stack_top - ")?
        .1
        .split_once(')')?
        .0
        .parse()
        .ok()?;
    let generated = block(heap, stack);
    let old = generated.replace("(NOLOAD) : ALIGN(8)", "ALIGN(8) (NOLOAD) :");
    [generated, old]
        .into_iter()
        .find(|s| text.starts_with(s))
        .map(|s| (heap, stack, s.len()))
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Placement {
    pub data: String,
    pub bss: String,
    pub targets: Vec<String>,
    pub custom: Vec<custom::Section>,
    pub custom_targets: Vec<String>,
}

impl Placement {
    pub fn label(&self) -> String {
        let mut label = format!(
            ".data → {} (load from FLASH) · .bss → {} · Writable regions: {}",
            self.data,
            self.bss,
            self.targets.join(", ")
        );
        for item in &self.custom {
            label.push_str(&format!(
                "\n{} → {} ({})",
                item.name,
                item.region,
                if item.region == "FLASH" {
                    "constants"
                } else {
                    "uninitialized"
                }
            ));
        }
        label
    }
}

fn section_text(data: &str, bss: &str) -> String {
    let template = STARTER.replace("\r\n", "\n");
    template
        .split_once("\n}")
        .unwrap()
        .1
        .strip_suffix("}\n")
        .unwrap()
        .replace("> RAM\n", &format!("> {bss}\n"))
        .replace("> RAM AT > FLASH", &format!("> {data} AT > FLASH"))
}

struct Layout {
    sections: std::ops::Range<usize>,
    custom: Vec<custom::Section>,
    reservations: std::ops::Range<usize>,
    sizes: Option<(u64, u64)>,
    data: String,
    bss: String,
}

fn layout(text: &str) -> Result<Layout, String> {
    let (_, end) = parse_regions(text)?;
    let start = end + 1;
    let tail = &text[start..];
    let mut targets = tail
        .lines()
        .filter_map(|line| line.strip_prefix("    } > "));
    let data = targets
        .next()
        .and_then(|line| line.strip_suffix(" AT > FLASH"))
        .ok_or(LAYOUT)?;
    let bss = targets.next().ok_or(LAYOUT)?;
    if [data, bss].iter().any(|name| {
        name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    }) {
        return Err(LAYOUT.into());
    }
    let sections = section_text(data, bss);
    let tail = tail.strip_prefix(&sections).ok_or(LAYOUT)?;
    let mid = start + sections.len();
    let (custom, bytes) = custom::parse(tail)?;
    let tail = &tail[bytes..];
    let (sizes, len) = match existing(tail) {
        Some((heap, stack, len)) => (Some((heap, stack)), len),
        None => (None, 0),
    };
    let rest = tail[len..].strip_prefix('}').ok_or(LAYOUT)?;
    if [rest, &text[..end]].iter().any(|s| {
        s.contains(".bw_")
            || s.contains("__bw_")
            || s.contains("SECTIONS")
            || s.contains("_stack_top =")
    }) {
        return Err(LAYOUT.into());
    }
    Ok(Layout {
        sections: start..mid,
        custom,
        reservations: mid + bytes..mid + bytes + len,
        sizes,
        data: data.into(),
        bss: bss.into(),
    })
}

pub(super) fn custom_span(text: &str) -> Result<std::ops::Range<usize>, String> {
    let l = layout(text)?;
    Ok(l.sections.end..l.reservations.start)
}

/// STM32CubeMX gives both sizes a name in its scripts.
static CUBE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*_Min_(Heap|Stack)_Size[ \t]*=[ \t]*([0-9A-Za-z]+)[ \t]*;").unwrap()
});

/// Where the sizes of the heap and the stack stand in a script of CubeMX.
fn cube_sizes(source: &str) -> Option<[(u64, Range<usize>); 2]> {
    let find = |name: &str| {
        let mut all = CUBE.captures_iter(source).filter(|found| &found[1] == name);
        let value = all.next()?.get(2)?;
        // Twice is not what CubeMX writes.
        all.next()
            .is_none()
            .then_some((number(value.as_str()).ok()?, value.range()))
    };
    Some([find("Heap")?, find("Stack")?])
}

/// Bytes for the heap and the stack. `None` if the script reserves nothing.
pub fn sizes(source: &str) -> Result<Option<(u64, u64)>, String> {
    if let Some([heap, stack]) = cube_sizes(source) {
        return Ok(Some((heap.0, stack.0)));
    }
    layout(&source.replace("\r\n", "\n")).map(|l| l.sizes)
}

pub fn placement(source: &str, regions: &[super::Region]) -> Result<Placement, String> {
    let l = layout(&source.replace("\r\n", "\n"))?;
    let targets: Vec<_> = regions
        .iter()
        .filter(|r| {
            r.bank
                .as_ref()
                .is_some_and(|b| matches!(b.name, "RAM" | "CCMRAM"))
                && r.attributes.contains('w')
                && !r.attributes.contains('!')
                && r.name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                && r.origin.is_multiple_of(4)
                && r.check().is_ok()
        })
        .map(|r| r.name.clone())
        .collect();
    if !targets.iter().any(|name| name == "RAM")
        || !targets.contains(&l.data)
        || !targets.contains(&l.bss)
    {
        return Err(
            "Use a reviewed STM32 starter with writable RAM and a matching blinkwright.toml."
                .into(),
        );
    }
    let mut custom_targets = targets.clone();
    if regions.iter().any(custom::allowed) {
        custom_targets.push("FLASH".into());
    }
    if l.custom
        .iter()
        .any(|item| !custom_targets.contains(&item.region))
    {
        return Err("Restore the target region of each custom section before editing.".into());
    }
    Ok(Placement {
        custom: l.custom,
        custom_targets,
        data: l.data,
        bss: l.bss,
        targets,
    })
}

pub fn place(path: &Path, source: &str, data: &str, bss: &str) -> Result<String, String> {
    let regions = for_file(path, source)?;
    for r in &regions {
        r.check()?;
    }
    let choices = placement(source, &regions)?;
    if ![data, bss]
        .iter()
        .all(|name| choices.targets.iter().any(|n| n == name))
    {
        return Err(format!(
            "Choose a writable region for each section from {}.",
            choices.targets.join(", ")
        ));
    }
    let mut text = source.replace("\r\n", "\n");
    let l = layout(&text)?;
    // The heap must follow RAM's cursor even when .bss ends in another bank.
    if let Some((heap, stack)) = l.sizes {
        text.replace_range(l.reservations, &block(heap, stack));
    }
    text.replace_range(l.sections, &section_text(data, bss));
    restore_endings(source, text)
}

pub fn split(path: &Path, source: &str, name: &str, length: &str) -> Result<String, String> {
    let regions = for_file(path, source)?;
    placement(source, &regions)?;
    if !name.starts_with("RAM")
        || name.len() <= 3
        || name.len() > 32
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || regions.iter().any(|r| r.name == name)
    {
        return Err("Choose a new RAM name such as RAM2 or RAM_BUFFER.".into());
    }
    let ram = regions.iter().find(|r| r.name == "RAM").ok_or(LAYOUT)?;
    let bytes = number(length)?;
    if bytes == 0 || bytes >= ram.length || !bytes.is_multiple_of(8) {
        return Err("Choose a nonzero multiple of eight bytes smaller than RAM.".into());
    }
    let remaining = ram.length - bytes;
    let smaller = super::change_for_file(
        path,
        source,
        "RAM",
        &format!("{:#010X}", ram.origin),
        &remaining.to_string(),
    )?;
    super::declare(
        path,
        &smaller,
        name,
        &(ram.origin + remaining).to_string(),
        length,
        "rw",
    )
}

pub(super) fn validate(ram: &super::Region, heap: u64, stack: u64) -> Result<(), String> {
    if stack == 0
        || !heap.is_multiple_of(8)
        || !stack.is_multiple_of(8)
        || !(ram.last + 1).is_multiple_of(8)
    {
        return Err(
            "Use a nonzero stack and align heap, stack and the end of RAM to eight bytes.".into(),
        );
    }
    if heap.checked_add(stack).is_none_or(|n| n > ram.length) {
        return Err("Reduce the heap and stack to fit RAM. Leave room for static data.".into());
    }
    Ok(())
}

pub fn draft(path: &Path, source: &str, heap: &str, stack: &str) -> Result<String, String> {
    let entries = for_file(path, source)?;
    for region in &entries {
        region.check()?;
    }
    let ram = entries
        .iter()
        .find(|r| r.name == "RAM" && r.attributes.contains('w') && !r.attributes.contains('!'))
        .ok_or("Define a writable RAM region first.")?;
    let (heap, stack) = (number(heap)?, number(stack)?);
    validate(ram, heap, stack)?;
    if let Some(places) = cube_sizes(source) {
        let mut text = source.to_owned();
        let mut changes = places
            .map(|(_, place)| place)
            .into_iter()
            .zip([heap, stack]);
        let (first, second) = (changes.next().unwrap(), changes.next().unwrap());
        let mut changes = [first, second];
        // From the end, so that the other place stays right.
        changes.sort_by_key(|(place, _)| std::cmp::Reverse(place.start));
        for (place, size) in changes {
            text.replace_range(place, &format!("{size:#x}"));
        }
        return Ok(text);
    }
    let mut text = source.replace("\r\n", "\n");
    let span = layout(&text)?.reservations;
    text.replace_range(span, &block(heap, stack));
    restore_endings(source, text)
}

pub(super) fn restore_endings(source: &str, mut text: String) -> Result<String, String> {
    if source.contains("\r\n") {
        if source.replace("\r\n", "").contains('\n') {
            return Err("Use consistent line endings before editing this script.".into());
        }
        text = text.replace('\n', "\r\n");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_heap_and_stack_of_cubemx() {
        let path = Path::new("STM32F401XX_FLASH.ld");
        let source = "MEMORY\n{\nRAM (xrw) : ORIGIN = 0x20000000, LENGTH = 96K\n}\n_Min_Heap_Size = 0x200;      /* heap  */\n_Min_Stack_Size = 0x400; /* stack */\n";
        assert_eq!(sizes(source).unwrap(), Some((512, 1024)));
        let text = draft(path, source, "0", "4K").unwrap();
        assert!(text.contains("_Min_Heap_Size = 0x0;      /* heap  */"));
        assert_eq!(sizes(&text).unwrap(), Some((0, 4096)));
        assert!(draft(path, source, "90K", "8K").is_err());
        assert!(draft(path, source, "1K", "0").is_err());
    }
    #[test]
    fn places_only_into_reviewed_writable_regions() {
        let root = crate::tests::folder("section-placement");
        let project = crate::create_project(&root, "device", "stm32f407vg").unwrap();
        let path = project.join("memory.ld");
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        let split_text = split(&path, &source, "RAM2", "8K").unwrap();
        let moved = place(&path, &split_text, "CCMRAM", "RAM2").unwrap();
        assert_eq!(place(&path, &moved, "RAM", "RAM").unwrap(), split_text);
        let (regions, banks) = super::super::memory_map(&path, &moved).unwrap();
        assert_eq!(banks.len(), 3);
        assert_eq!(banks[1].assigned, 128 * 1024);
        assert_eq!(placement(&moved, &regions).unwrap().targets.len(), 3);
        for bad in ["FLASH", "BOOT", "RAM2;", "OTHER"] {
            assert!(place(&path, &moved, bad, "RAM").is_err());
        }
        for size in ["0", "9", "128K", "1M"] {
            assert!(split(&path, &source, "RAM2", size).is_err());
        }
        assert!(split(&path, &moved, "RAM2", "8K").is_err());
        assert!(
            place(
                &path,
                &moved.replace("RAM2 (rw)", "RAM2 (!a)"),
                "RAM",
                "RAM2"
            )
            .is_err()
        );
        assert!(
            place(
                &path,
                &moved.replace("*(.data*)", "*(.custom*)"),
                "RAM",
                "RAM"
            )
            .is_err()
        );
        assert!(
            super::super::change_for_file(&path, &moved, "CCMRAM", "0x10000000", "65K").is_err()
        );
        assert!(
            draft(&path, &moved, "1K", "2K")
                .unwrap()
                .contains("> CCMRAM AT > FLASH")
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn places_and_resizes_only_intact_starter_sections() {
        let root = crate::tests::folder("ram-layout");
        let folder = crate::create_project(&root, "example", "stm32f401cc").unwrap();
        let path = folder.join("memory.ld");
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        assert_eq!(sizes(&source).unwrap(), None);
        let first = draft(&path, &source, "1K", "0x800").unwrap();
        assert_eq!(sizes(&first).unwrap(), Some((1024, 2048)));
        assert!(super::super::change_for_file(&path, &first, "RAM", "0x20000000", "2K").is_err());
        let next = draft(&path, &first, "0", "4K").unwrap();
        assert_eq!(sizes(&next).unwrap(), Some((0, 4096)));
        assert_eq!(
            next.replace(&block(0, 4096).replace('\n', "\r\n"), ""),
            source
        );
        assert!(draft(&path, &first.replace("__bw_heap_end", "custom"), "0", "8").is_err());
        assert!(draft(&path, &source.replace(".bss (NOLOAD)", ".foo"), "0", "8").is_err());
        for (heap, stack) in [
            ("0", "0"),
            ("3", "8"),
            ("1K", "64K"),
            ("18446744073709551608", "8"),
        ] {
            assert!(draft(&path, &source, heap, stack).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
