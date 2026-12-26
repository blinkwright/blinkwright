//! The partitions of the flash. Who wants more room for the settings says how
//! much, and the slots for the program share what is left. The result stands in
//! one marked part of the overlay, which is written anew after each change.

use api::{FlashPartition, PartitionChange, PartitionMemory};
use serde::Deserialize;

pub const MARKS: [&str; 2] = [
    "/* Partitions of the flash. Blinkwright writes this part anew. */",
    "/* End of the partitions. */",
];
const KIB: u64 = 1024;
const BOOT: &str = "boot_partition";
const SLOTS: [&str; 2] = ["slot0_partition", "slot1_partition"];
const STORAGE: &str = "storage_partition";
const SUFFIX: &str = "_partition";

#[derive(Clone, Debug, Deserialize)]
pub struct Memory {
    pub name: String,
    pub path: String,
    pub reference: String,
    pub size: u64,
    pub address: Option<u64>,
    /// What is erased together. 0 if it is not known or differs.
    pub block: u64,
    pub sectors: Vec<u64>,
    pub r#box: String,
    pub box_name: String,
    pub is_mapped: bool,
    pub is_main: bool,
    pub partitions: Vec<Partition>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Partition {
    /// A label, or the path of a partition without one.
    pub name: String,
    pub title: String,
    pub offset: u64,
    pub size: u64,
    pub read_only: bool,
    pub is_mapped: bool,
    /// Why it cannot be changed here.
    pub locked: String,
    pub holds_program: bool,
}

impl Partition {
    fn end(&self) -> u64 {
        self.offset + self.size
    }

    /// As the window calls it, with its label.
    fn full_name(&self) -> String {
        project::zephyr::partitions::full_name(&self.name, &self.title)
    }

    fn is_slot(&self) -> bool {
        SLOTS.contains(&self.name.as_str())
    }
}

/// The slots for the program, and the most that each can have.
struct Share {
    slots: Vec<usize>,
    each: u64,
}

impl Memory {
    /// Where something can begin or end, if the blocks differ.
    fn edges(&self) -> Vec<u64> {
        let mut edges = vec![0];
        for sector in &self.sectors {
            let next = edges[edges.len() - 1] + sector;
            if next > self.size {
                break;
            }
            edges.push(next);
        }
        edges
    }

    fn is_edge(&self, place: u64) -> bool {
        match (self.sectors.is_empty(), self.block) {
            (false, _) => self.edges().contains(&place),
            (true, 0) => true,
            (true, block) => place.is_multiple_of(block) || place == self.size,
        }
    }

    /// Lays out all partitions again. Those before the slots keep their order
    /// from the start, those behind stay at the end, and the slots share the
    /// rest. `wanted` is the size of a slot, if it was given.
    fn settle(&mut self, before: &[Partition], wanted: Option<u64>) -> Result<Share, String> {
        let block = self.block;
        let up = |place: u64| place.next_multiple_of(block);
        let parts = &mut self.partitions;
        let slots: Vec<_> = (0..parts.len()).filter(|i| parts[*i].is_slot()).collect();
        let (first, last) = (slots[0], slots[slots.len() - 1]);
        // Free space that the board keeps between two partitions stays.
        let gap = |name: &str| {
            let place = before.iter().position(|one| one.name == name)?;
            let start = place.checked_sub(1).map_or(0, |i| up(before[i].end()));
            before[place].offset.checked_sub(start)
        };
        let gap_after = |name: &str| {
            let place = before.iter().position(|one| one.name == name)?;
            let next = before.get(place + 1).map_or(self.size, |one| one.offset);
            next.checked_sub(before[place].end())
        };
        let mut end = self.size;
        for part in parts[last + 1..].iter_mut().rev() {
            let start = end.checked_sub(gap_after(&part.name).unwrap_or(0) + part.size);
            let Some(start) = start else {
                return Err(too_large(&self.name));
            };
            part.offset = start / block * block;
            end = part.offset;
        }
        let mut next = 0;
        for part in &mut parts[..first] {
            part.offset = up(next) + gap(&part.name).unwrap_or(0);
            next = part.end();
        }
        let start = up(next) + gap(&parts[first].name).unwrap_or(0);
        let between = parts[first..last].iter().filter(|one| !one.is_slot());
        let between: u64 = between.map(|one| up(one.size)).sum();
        let room = end.saturating_sub(start + between);
        let each = room / slots.len() as u64 / block * block;
        let size = wanted.unwrap_or(each);
        if size == 0 || size > each {
            return Err(too_large(&self.name));
        }
        next = start;
        for part in &mut parts[first..=last] {
            if part.is_slot() {
                part.size = size;
            }
            part.offset = next;
            next = up(part.end());
        }
        Ok(Share { slots, each })
    }

    /// Slots that filled the memory go on to do so. Others keep their size as
    /// long as there is room.
    fn lay_out(&mut self, before: &[Partition]) -> Result<(), String> {
        let mut old = self.clone();
        old.partitions = before.to_vec();
        let share = old.settle(before, None);
        let size = before.iter().find(|one| one.is_slot()).map(|one| one.size);
        let smaller = size.filter(|size| share.is_ok_and(|share| *size < share.each));
        let share = self.settle(before, None)?;
        if let Some(size) = smaller.filter(|size| *size < share.each) {
            self.settle(before, Some(size))?;
        }
        Ok(())
    }

    fn has_slots(&self) -> bool {
        self.block > 0 && self.partitions.iter().any(Partition::is_slot)
    }

    /// Free places from the start to the end, each with its length.
    fn gaps(&self) -> Vec<(u64, u64)> {
        let mut gaps = Vec::new();
        let mut next = 0;
        for part in &self.partitions {
            if part.offset > next {
                gaps.push((next, part.offset));
            }
            next = next.max(part.end());
        }
        if next < self.size {
            gaps.push((next, self.size));
        }
        gaps
    }

    fn resize(&mut self, index: usize, size: u64) -> Result<(), String> {
        let before = self.partitions.clone();
        let name = before[index].full_name();
        if self.has_slots() {
            let size = size.max(1).next_multiple_of(self.block);
            if before[index].is_slot() {
                self.settle(&before, Some(size))?;
            } else {
                self.partitions[index].size = size;
                self.lay_out(&before)?;
            }
            return Ok(());
        }
        if self.block == 0 && self.sectors.is_empty() {
            return Err(format!(
                "nobody tells how large the blocks of {} are. Give {name} an exact address and size from the reference manual",
                self.name
            ));
        }
        let next = before.get(index + 1).map_or(self.size, |one| one.offset);
        let part = &before[index];
        let end = part.offset + size.max(1);
        let end = match self.sectors.is_empty() {
            true => Some(end.next_multiple_of(self.block)),
            false => self.edges().into_iter().find(|edge| *edge >= end),
        };
        if let Some(end) = end.filter(|end| *end <= next) {
            self.partitions[index].size = end - part.offset;
            return Ok(());
        }
        // There may be room before it.
        let start = index.checked_sub(1).map_or(0, |i| before[i].end());
        let wanted = part.end().checked_sub(size);
        let wanted = wanted.and_then(|wanted| match self.sectors.is_empty() {
            true => Some(wanted / self.block * self.block),
            false => self.edges().into_iter().rfind(|edge| *edge <= wanted),
        });
        let Some(offset) = wanted.filter(|place| *place >= start) else {
            return Err(format!(
                "there is no free space for this beside {name}. Make another one smaller first"
            ));
        };
        self.partitions[index].size = part.end() - offset;
        self.partitions[index].offset = offset;
        Ok(())
    }

    fn add(&mut self, name: &str, size: u64) -> Result<(), String> {
        let mut new = Partition {
            name: name.into(),
            title: name.trim_end_matches(SUFFIX).into(),
            offset: 0,
            size,
            read_only: false,
            is_mapped: self.is_mapped,
            locked: String::new(),
            holds_program: false,
        };
        let before = self.partitions.clone();
        if self.has_slots() {
            new.size = size.max(1).next_multiple_of(self.block);
            let last = before.iter().rposition(Partition::is_slot).unwrap_or(0);
            self.partitions.insert(last + 1, new);
            return self.lay_out(&before);
        }
        let place = self.gaps().into_iter().rev().find_map(|(start, end)| {
            let wanted = end.checked_sub(size.max(1))?;
            let (first, end) = match (self.sectors.is_empty(), self.block) {
                (false, _) => {
                    let edges = self.edges();
                    let end = *edges.iter().rfind(|edge| **edge <= end)?;
                    let wanted = end.checked_sub(size.max(1))?;
                    (*edges.iter().rfind(|edge| **edge <= wanted)?, end)
                }
                (true, 0) => (wanted, end),
                (true, block) => {
                    let end = end / block * block;
                    (end.checked_sub(size.max(1))? / block * block, end)
                }
            };
            (first >= start).then_some((first, end))
        });
        let Some((start, end)) = place else {
            return Err(format!(
                "{} has no free space for this. Make another partition smaller first",
                self.name
            ));
        };
        (new.offset, new.size) = (start, end - start);
        self.partitions.push(new);
        self.partitions.sort_by_key(|one| one.offset);
        Ok(())
    }

    fn remove(&mut self, index: usize) -> Result<(), String> {
        let before = self.partitions.clone();
        let old = &before[index];
        if old.holds_program {
            return Err("the program is in this partition, so it has to stay".into());
        }
        self.partitions.remove(index);
        match self.has_slots() {
            true => self.lay_out(&before),
            false => Ok(()),
        }
    }

    /// For `MCUboot`, two versions of the program, and settings.
    fn divide(&mut self) -> Result<(), String> {
        if !self.partitions.is_empty() {
            return Err(format!("{} is divided already", self.name));
        }
        if self.block == 0 {
            let why = match self.sectors.is_empty() {
                true => "are not known",
                false => "differ in size",
            };
            return Err(format!(
                "the blocks of {} {why}, so it cannot be divided by itself. Add the partitions one by one",
                self.name
            ));
        }
        let boot = (64 * KIB).next_multiple_of(self.block);
        let storage = if self.size <= 256 * KIB { 8 } else { 32 } * KIB;
        let storage = storage.next_multiple_of(self.block);
        let room = self.size.saturating_sub(boot + storage) / 2 / self.block * self.block;
        if room < 16 * KIB {
            return Err(format!(
                "{} is too small for a bootloader and two versions of the program",
                self.name
            ));
        }
        let end = self.size / self.block * self.block;
        let parts = [
            (BOOT, "mcuboot", 0, boot),
            (SLOTS[0], "image-0", boot, room),
            (SLOTS[1], "image-1", boot + room, room),
            (STORAGE, "storage", end - storage, storage),
        ];
        self.partitions = parts
            .map(|(name, title, offset, size)| Partition {
                name: name.into(),
                title: title.into(),
                offset,
                size,
                read_only: false,
                is_mapped: self.is_mapped,
                locked: String::new(),
                holds_program: name == SLOTS[0],
            })
            .into();
        Ok(())
    }

    /// The largest size that [`Self::add`] accepts.
    fn room(&self) -> u64 {
        if self.has_slots() {
            let mut free = self.clone();
            let share = free.settle(&self.partitions, None);
            return share.map_or(0, |share| {
                (share.each - self.block) * share.slots.len() as u64
            });
        }
        let inside = |(start, end): (u64, u64)| {
            let edges = self.edges().into_iter();
            let edges = edges.filter(|edge| (start..=end).contains(edge));
            let edges: Vec<_> = edges.collect();
            match (self.sectors.is_empty(), self.block) {
                (false, _) => edges.last().zip(edges.first()).map_or(0, |(b, a)| b - a),
                (true, 0) => end - start,
                (true, block) => {
                    let start = start.next_multiple_of(block);
                    (end / block * block).saturating_sub(start)
                }
            }
        };
        self.gaps().into_iter().map(inside).max().unwrap_or(0)
    }

    /// The largest size that [`Self::resize`] accepts.
    fn most(&self, index: usize) -> u64 {
        let part = &self.partitions[index];
        if !self.has_slots() {
            let next = self.partitions.get(index + 1);
            let next = next.map_or(self.size, |one| one.offset);
            let start = index.checked_sub(1).map_or(0, |i| self.partitions[i].end());
            return (next - part.offset).max(part.end() - start);
        }
        let mut free = self.clone();
        let Ok(share) = free.settle(&self.partitions, None) else {
            return part.size;
        };
        match part.is_slot() {
            true => share.each,
            // A slot of nothing helps nobody.
            false => part.size + (share.each - self.block) * share.slots.len() as u64,
        }
    }
}

fn too_large(memory: &str) -> String {
    format!("{memory} has no room for this. Choose a smaller size")
}

/// The partition with this label, also without its usual end, or by its title.
fn find(memories: &[Memory], name: &str) -> Result<(usize, usize), String> {
    let name = name.trim().trim_start_matches('&');
    let long = format!("{name}{SUFFIX}");
    let is = |test: &dyn Fn(&Partition) -> bool| {
        let mut all = memories.iter().enumerate();
        all.find_map(|(m, memory)| Some((m, memory.partitions.iter().position(test)?)))
    };
    is(&|one| one.name == name)
        .or_else(|| is(&|one| one.name == long))
        .or_else(|| is(&|one| one.title == name))
        .ok_or_else(|| format!("there is no partition {name}"))
}

/// A label for the devicetree, with the end that all of them have.
fn label(name: &str) -> Result<String, String> {
    let name = name.trim().replace('-', "_");
    let mut letters = name.chars();
    let is_first = letters
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    if !is_first || !letters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(
            "a name has small letters, digits and _, and begins with a letter, like `files`".into(),
        );
    }
    Ok(match name.ends_with(SUFFIX) {
        true => name,
        false => name + SUFFIX,
    })
}

pub fn change(
    memories: &mut Vec<Memory>,
    base: &[Memory],
    change: &PartitionChange,
) -> Result<(), String> {
    let before = memories.clone();
    match change {
        PartitionChange::Resize { name, size } => {
            let (memory, index) = find(memories, name)?;
            memories[memory].resize(index, *size)?;
        }
        PartitionChange::Place { name, offset, size } => {
            let (memory, index) = find(memories, name)?;
            let parts = &mut memories[memory].partitions;
            (parts[index].offset, parts[index].size) = (*offset, *size);
            parts.sort_by_key(|one| one.offset);
        }
        PartitionChange::Add { memory, name, size } => {
            let name = label(name)?;
            if find(memories, &name).is_ok() {
                return Err(format!("there is already a partition {name}"));
            }
            let wanted = memory.trim();
            let place = memories.iter().position(|one| match wanted {
                "" => one.is_main,
                _ => one.name == wanted || one.path == wanted,
            });
            let place = place.ok_or_else(|| format!("there is no memory {wanted}"))?;
            memories[place].add(&name, *size)?;
        }
        PartitionChange::Remove { name } => {
            let (memory, index) = find(memories, name)?;
            memories[memory].remove(index)?;
        }
        PartitionChange::Divide { memory } => {
            let wanted = memory.trim();
            let mut all = memories.iter_mut();
            let found = all.find(|one| match wanted {
                "" => one.is_main,
                _ => one.name == wanted,
            });
            found
                .ok_or_else(|| format!("there is no memory {wanted}"))?
                .divide()?;
        }
        PartitionChange::Reset {} => *memories = base.to_vec(),
    }
    // What is locked may not even move because of another one.
    for (old, new) in before.iter().zip(&*memories) {
        let locked = old.partitions.iter().filter(|one| !one.locked.is_empty());
        for part in locked {
            if !new.partitions.contains(part) && !matches!(change, PartitionChange::Reset {}) {
                return Err(format!(
                    "{} cannot be changed here. {}. Write it in the overlay",
                    part.full_name(),
                    part.locked
                ));
            }
        }
    }
    check(&before, memories)
}

/// What no build and no chip would accept.
fn check(before: &[Memory], memories: &[Memory]) -> Result<(), String> {
    for memory in memories {
        let mut last: Option<&Partition> = None;
        for part in &memory.partitions {
            let name = &part.full_name();
            if part.size == 0 {
                return Err(format!("{name} needs a size"));
            }
            if part
                .offset
                .checked_add(part.size)
                .is_none_or(|end| end > memory.size)
            {
                return Err(format!(
                    "{name} goes beyond the end of {}, at {:#x}",
                    memory.name, memory.size
                ));
            }
            let is_same = |part| before.iter().any(|one| one.partitions.contains(part));
            let is_old = is_same(part);
            // What the board itself has twice is its own matter.
            let last_one = last.filter(|last| last.end() > part.offset);
            if let Some(last) = last_one.filter(|last| !is_old || !is_same(last)) {
                return Err(format!("{} and {name} overlap", last.full_name()));
            }
            if !is_old {
                for place in [part.offset, part.end()] {
                    if !memory.is_edge(place) {
                        return Err(edge(memory, name, place));
                    }
                }
            }
            last = Some(part);
        }
    }
    Ok(())
}

fn edge(memory: &Memory, name: &str, place: u64) -> String {
    let edges = memory.edges();
    let text = match memory.sectors.is_empty() {
        true => format!("a multiple of {:#x}", memory.block),
        false => {
            let below = edges.iter().rfind(|one| **one < place).unwrap_or(&0);
            let above = edges.iter().find(|one| **one > place);
            format!("{below:#x} or {:#x}", above.unwrap_or(&memory.size))
        }
    };
    format!(
        "{name} would begin or end at {place:#x}, inside of a block that is erased as a whole. Use {text}"
    )
}

/// What the user should know before saving. Compares with what is saved now.
pub fn warnings(before: &[Memory], after: &[Memory], program: u64) -> Vec<String> {
    let mut result = Vec::new();
    let all = |memories: &[Memory]| -> Vec<Partition> {
        memories
            .iter()
            .flat_map(|one| one.partitions.clone())
            .collect()
    };
    let (old, new) = (all(before), all(after));
    let get = |parts: &[Partition], name: &str| parts.iter().find(|one| one.name == name).cloned();
    let differs = |name: &str| {
        let (a, b) = (get(&old, name), get(&new, name));
        let place = |one: Partition| (one.offset, one.size);
        a.is_some() && a.map(place) != b.map(place)
    };
    let has_boot = get(&new, BOOT).is_some();
    if has_boot && (differs(BOOT) || SLOTS.iter().any(|slot| differs(slot))) {
        result.push(
            "Chips with a bootloader (MCUboot) need it built and written again. The old one \
             looks for the program in its old place, and does not start it."
                .into(),
        );
    }
    let kept = old.iter().filter(|one| {
        let is_program = one.is_slot() || one.name == BOOT || one.name.starts_with("scratch");
        !is_program && differs(&one.name)
    });
    let kept: Vec<_> = kept.map(Partition::full_name).collect();
    if !kept.is_empty() {
        result.push(format!(
            "What was saved in {} is lost on chips that are in use. Its place changes, so it is \
             erased or no longer found.",
            kept.join(" and ")
        ));
    }
    let slots = SLOTS.map(|slot| get(&new, slot));
    if has_boot && new != old {
        match &slots {
            [Some(first), Some(second)] if first.size != second.size => result.push(format!(
                "{} and {} differ in size. The usual ways to install an update need both of \
                     the same size.",
                first.full_name(),
                second.full_name()
            )),
            [Some(_), None] => result.push(format!(
                "There is no place for the next version ({}). An update that fails then \
                     leaves no program, and MCUboot needs its option for a single slot.",
                SLOTS[1]
            )),
            _ => {}
        }
    }
    let home = new.iter().find(|one| one.holds_program);
    if let Some(home) = home.filter(|home| program > home.size) {
        result.push(format!(
            "The program of the last build is too large for this. It has {}, and {} has {}.",
            size_text(program),
            home.full_name(),
            size_text(home.size)
        ));
    }
    result
}

fn size_text(bytes: u64) -> String {
    project::linker::arrange::size_text(bytes)
}

/// The part of the overlay that turns the partitions of the board into these.
/// `None` if there is nothing to turn.
pub fn text(base: &[Memory], new: &[Memory], names_program: bool) -> Option<String> {
    let mut deleted = String::new();
    let mut written = String::new();
    for (old, new) in base.iter().zip(new) {
        let is_new = |part: &&Partition| !old.partitions.contains(part);
        let gone = old
            .partitions
            .iter()
            .filter(|one| !new.partitions.contains(one));
        for part in gone {
            deleted += &format!("/delete-node/ {};\n", reference(&part.name));
        }
        let parts: Vec<_> = new.partitions.iter().filter(is_new).collect();
        if !parts.is_empty() {
            // Around them is what the board has, not what an earlier change made.
            written += &nodes(old, &parts);
        }
    }
    if deleted.is_empty() && written.is_empty() {
        return None;
    }
    let chosen = match names_program {
        true => format!(
            "/ {{\n\tchosen {{\n\t\tzephyr,code-partition = &{};\n\t}};\n}};\n",
            SLOTS[0]
        ),
        false => String::new(),
    };
    Some(format!(
        "{}\n{deleted}{written}{chosen}{}",
        MARKS[0], MARKS[1]
    ))
}

/// The same part for MCUboot, which must not become the program itself.
pub fn for_bootloader(overlay: &str) -> Option<String> {
    let begin = overlay.find(MARKS[0])?;
    let end = begin + overlay[begin..].find(MARKS[1])? + MARKS[1].len();
    let part = overlay[begin..end].replace("\r\n", "\n");
    Some(match part.find("/ {\n\tchosen {") {
        Some(chosen) => format!("{}{}", &part[..chosen], MARKS[1]),
        None => part,
    })
}

fn reference(name: &str) -> String {
    match name.starts_with('/') {
        true => format!("&{{{name}}}"),
        false => format!("&{name}"),
    }
}

fn nodes(memory: &Memory, parts: &[&Partition]) -> String {
    let is_nested = memory.r#box.is_empty() || !memory.box_name.is_empty();
    let depth = if is_nested { 2 } else { 1 };
    let tabs = "\t".repeat(depth);
    let mut inner = String::new();
    if memory.r#box.is_empty() {
        inner += match memory.is_mapped {
            true => "\t\tranges;\n",
            false => "\t\tcompatible = \"fixed-partitions\";\n",
        };
        inner += "\t\t#address-cells = <1>;\n\t\t#size-cells = <1>;\n";
    }
    for part in parts {
        let label = match part.name.starts_with('/') {
            true => String::new(),
            false => format!("{}: ", part.name),
        };
        inner += &format!("{tabs}{label}partition@{:x} {{\n", part.offset);
        if part.is_mapped {
            inner += &format!("{tabs}\tcompatible = \"zephyr,mapped-partition\";\n");
        }
        if !part.title.is_empty() {
            let title = part.title.replace('\\', "\\\\").replace('"', "\\\"");
            inner += &format!("{tabs}\tlabel = \"{title}\";\n");
        }
        inner += &format!("{tabs}\treg = <{:#x} {:#x}>;\n", part.offset, part.size);
        if part.read_only {
            inner += &format!("{tabs}\tread-only;\n");
        }
        inner += &format!("{tabs}}};\n");
    }
    if !is_nested {
        return format!("{} {{\n{inner}}};\n", memory.r#box);
    }
    let name = match memory.box_name.as_str() {
        "" => "partitions",
        name => name,
    };
    format!("{} {{\n\t{name} {{\n{inner}\t}};\n}};\n", memory.reference)
}

/// The overlay with this part in place of the one before.
pub fn replace(overlay: &str, part: Option<&str>) -> String {
    let line_end = if overlay.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let begin = overlay.find(MARKS[0]);
    let end = overlay.find(MARKS[1]).map(|end| end + MARKS[1].len());
    if let (Some(begin), Some(end)) = (begin, end)
        && begin < end
    {
        let (before, after) = (&overlay[..begin], &overlay[end..]);
        return match part {
            Some(part) => format!("{before}{}{after}", part.replace('\n', line_end)),
            None => {
                let after = after.trim_start_matches(['\r', '\n']);
                let before = before.trim_end_matches(['\r', '\n']);
                let gap = match (before.is_empty(), after.is_empty()) {
                    (true, _) => String::new(),
                    (false, true) => line_end.into(),
                    (false, false) => line_end.repeat(2),
                };
                format!("{before}{gap}{after}")
            }
        };
    }
    match part {
        Some(part) => super::overlay::append(overlay, &format!("{part}\n")),
        None => overlay.to_owned(),
    }
}

pub fn shown(memories: &[Memory], base: &[Memory]) -> Vec<PartitionMemory> {
    let show = |(memory, base): (&Memory, &Memory)| PartitionMemory {
        name: memory.name.clone(),
        size: memory.size,
        address: memory.address,
        block: memory.block,
        is_main: memory.is_main,
        room: memory.room(),
        can_divide: memory.partitions.is_empty() && memory.clone().divide().is_ok(),
        partitions: memory
            .partitions
            .iter()
            .enumerate()
            .map(|(index, part)| FlashPartition {
                name: part.name.clone(),
                title: part.title.clone(),
                offset: part.offset,
                size: part.size,
                most: memory.most(index),
                holds_program: part.holds_program,
                locked: part.locked.clone(),
                own: !base.partitions.contains(part),
            })
            .collect(),
    };
    memories.iter().zip(base).map(show).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flash of an nRF54L15 as Zephyr divides it, or another one.
    fn flash(size: u64, block: u64, parts: &[(&str, u64, u64)]) -> Vec<Memory> {
        let part = |(name, offset, size): &(&str, u64, u64)| Partition {
            name: (*name).into(),
            title: (*name).trim_end_matches(SUFFIX).into(),
            offset: *offset,
            size: *size,
            read_only: false,
            is_mapped: true,
            locked: String::new(),
            holds_program: *name == SLOTS[0],
        };
        vec![Memory {
            name: "flash0".into(),
            path: "/soc/flash@0".into(),
            reference: "&flash0".into(),
            size,
            address: Some(0),
            block,
            sectors: Vec::new(),
            r#box: "&{/soc/flash@0/partitions}".into(),
            box_name: "partitions".into(),
            is_mapped: true,
            is_main: true,
            partitions: parts.iter().map(part).collect(),
        }]
    }

    fn nordic() -> Vec<Memory> {
        let parts = [
            (BOOT, 0, 0xf800),
            (SLOTS[0], 0x10000, 0xb2000),
            (SLOTS[1], 0xc2000, 0xb2000),
            (STORAGE, 0x174000, 0x9000),
        ];
        flash(0x17d000, 0x1000, &parts)
    }

    fn resize(name: &str, size: u64) -> PartitionChange {
        PartitionChange::Resize {
            name: name.into(),
            size,
        }
    }

    fn remove(name: &str) -> PartitionChange {
        PartitionChange::Remove { name: name.into() }
    }

    fn add(name: &str, size: u64) -> PartitionChange {
        PartitionChange::Add {
            memory: String::new(),
            name: name.into(),
            size,
        }
    }

    fn after(
        base: &[Memory],
        changes: &[PartitionChange],
    ) -> Result<Vec<(String, u64, u64)>, String> {
        let mut all = base.to_vec();
        for one in changes {
            change(&mut all, base, one)?;
        }
        let parts = all[0].partitions.iter();
        Ok(parts
            .map(|one| {
                (
                    one.name.trim_end_matches(SUFFIX).into(),
                    one.offset,
                    one.size,
                )
            })
            .collect())
    }

    fn is(found: Result<Vec<(String, u64, u64)>, String>, wanted: &[(&str, u64, u64)]) {
        let wanted: Vec<_> = wanted
            .iter()
            .map(|(a, b, c)| ((*a).into(), *b, *c))
            .collect();
        assert_eq!(found, Ok(wanted));
    }

    #[test]
    fn the_slots_share_what_is_left() {
        let base = nordic();
        // 64 KB of settings, which both slots pay for.
        is(
            after(&base, &[resize("storage", 0x10000)]),
            &[
                ("boot", 0, 0xf800),
                ("slot0", 0x10000, 0xae000),
                ("slot1", 0xbe000, 0xae000),
                ("storage", 0x16d000, 0x10000),
            ],
        );
        // And get back.
        let back = [resize("storage", 0x10000), resize("storage", 0x9000)];
        assert_eq!(after(&base, &back), after(&base, &[]));
        is(
            after(&base, &[resize("boot", 0x14000)]),
            &[
                ("boot", 0, 0x14000),
                ("slot0", 0x14000, 0xb0000),
                ("slot1", 0xc4000, 0xb0000),
                ("storage", 0x174000, 0x9000),
            ],
        );
        is(
            after(&base, &[add("files", 100_000)]),
            &[
                ("boot", 0, 0xf800),
                ("slot0", 0x10000, 0xa5000),
                ("slot1", 0xb5000, 0xa5000),
                ("files", 0x15b000, 0x19000),
                ("storage", 0x174000, 0x9000),
            ],
        );
        is(
            after(&base, &[remove("slot1")]),
            &[
                ("boot", 0, 0xf800),
                ("slot0", 0x10000, 0x164000),
                ("storage", 0x174000, 0x9000),
            ],
        );
        is(
            after(&base, &[remove("boot"), remove("slot1")]),
            &[("slot0", 0, 0x174000), ("storage", 0x174000, 0x9000)],
        );
    }

    #[test]
    fn a_smaller_slot_stays_small() {
        let changes = [resize("slot0", 0x80000), resize("storage", 0x10000)];
        is(
            after(&nordic(), &changes),
            &[
                ("boot", 0, 0xf800),
                ("slot0", 0x10000, 0x80000),
                ("slot1", 0x90000, 0x80000),
                ("storage", 0x16d000, 0x10000),
            ],
        );
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let base = nordic();
        let place = |name: &str, offset, size| PartitionChange::Place {
            name: name.into(),
            offset,
            size,
        };
        let wrong = [
            (resize("storage", 0x200000), "no room"),
            (resize("slot0", 0xb3000), "no room"),
            (remove("slot0"), "has to stay"),
            (remove("nothing"), "no partition"),
            (add("storage", 0x1000), "already"),
            (add("Files 1", 0x1000), "small letters"),
            (place("storage", 0x174000, 0xa000), "beyond the end"),
            (place("storage", u64::MAX, 0xa000), "beyond the end"),
            (place("storage", 0x173000, 0xa000), "overlap"),
            (place("slot1", 0xc1000, 0xb2000), "overlap"),
            (place("storage", 0x174800, 0x8800), "erased as a whole"),
        ];
        for (one, why) in wrong {
            let answer = after(&base, std::slice::from_ref(&one)).unwrap_err();
            assert!(answer.contains(why), "{one:?}: {answer}");
        }
        for (index, part) in base[0].partitions.iter().enumerate() {
            let most = base[0].most(index);
            assert!(
                after(&base, &[resize(&part.name, most)]).is_ok(),
                "{part:?}"
            );
            let more = [resize(&part.name, most + 0x1000)];
            assert!(after(&base, &more).is_err(), "{part:?}");
        }
        let room = base[0].room();
        assert!(after(&base, &[add("files", room)]).is_ok());
        assert!(after(&base, &[add("files", room + 0x2000)]).is_err());
        let mut locked = nordic();
        locked[0].partitions[1].locked = "It is divided again".into();
        let answer = after(&locked, &[resize("storage", 0x10000)]).unwrap_err();
        assert!(answer.contains("Program (slot0_partition) cannot be changed here"));
        assert!(after(&locked, &[place("storage", 0x175000, 0x8000)]).is_ok());
    }

    /// The blocks of an STM32F4 are 16, 64 and 128 KB.
    #[test]
    fn keeps_to_the_blocks_of_an_stm32f4() {
        let parts = [(BOOT, 0, 0x10000), (SLOTS[0], 0x20000, 0x20000)];
        let mut base = flash(0x80000, 0, &parts);
        base[0].sectors = [vec![0x4000; 4], vec![0x10000], vec![0x20000; 7]].concat();
        let found = after(&base, &[resize("boot", 0x11000), add("files", 1000)]);
        is(
            found,
            &[
                ("boot", 0, 0x20000),
                ("slot0", 0x20000, 0x20000),
                ("files", 0x60000, 0x20000),
            ],
        );
        let place = PartitionChange::Place {
            name: "boot".into(),
            offset: 0,
            size: 0x14000,
        };
        let answer = after(&base, &[place]).unwrap_err();
        assert!(answer.contains("0x10000 or 0x20000"), "{answer}");
        let divide = PartitionChange::Divide {
            memory: String::new(),
        };
        base[0].partitions.clear();
        assert!(
            after(&base, &[divide])
                .unwrap_err()
                .contains("differ in size")
        );
        base[0].sectors.clear();
        base[0].partitions = flash(1, 0, &parts)[0].partitions.clone();
        let answer = after(&base, &[resize("boot", 0x8000)]).unwrap_err();
        assert!(answer.contains("nobody tells"), "{answer}");
    }

    #[test]
    fn divides_an_empty_flash() {
        let divide = PartitionChange::Divide {
            memory: String::new(),
        };
        is(
            after(&flash(0x80000, 0x1000, &[]), &[divide]),
            &[
                ("boot", 0, 0x10000),
                ("slot0", 0x10000, 0x34000),
                ("slot1", 0x44000, 0x34000),
                ("storage", 0x78000, 0x8000),
            ],
        );
    }

    #[test]
    fn tells_what_is_lost() {
        let base = nordic();
        let mut new = base.clone();
        assert!(warnings(&base, &new, 0x1000).is_empty());
        change(&mut new, &base, &resize("storage", 0x10000)).unwrap();
        let found = warnings(&base, &new, 0xaf000);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].contains("MCUboot") && found[1].contains("Settings (storage_partition)"));
        assert!(found[2].contains("700 KB"));
        change(&mut new, &base, &remove("slot1")).unwrap();
        assert!(
            warnings(&base, &new, 0)
                .iter()
                .any(|one| one.contains("no place for the next version"))
        );
    }

    #[test]
    fn writes_only_its_own_part_of_the_overlay() {
        let base = nordic();
        let mut new = base.clone();
        change(
            &mut new,
            &base,
            &PartitionChange::Place {
                name: "storage".into(),
                offset: 0x175000,
                size: 0x8000,
            },
        )
        .unwrap();
        let part = text(&base, &new, false).unwrap();
        let wanted = "/delete-node/ &storage_partition;\n&flash0 {\n\tpartitions {\n\t\t\
                      storage_partition: partition@175000 {\n\t\t\tcompatible = \
                      \"zephyr,mapped-partition\";\n\t\t\tlabel = \"storage\";\n\t\t\t\
                      reg = <0x175000 0x8000>;\n\t\t};\n\t};\n};\n";
        assert_eq!(part, format!("{}\n{wanted}{}", MARKS[0], MARKS[1]));

        for own in [
            "",
            "&uart0 {\n\tcurrent-speed = <9600>;\n};\n",
            "&a {\r\n};\r\n",
        ] {
            let once = replace(own, Some(&part));
            assert_eq!(replace(&once, Some(&part)), once);
            assert_eq!(replace(&once, None), own);
            assert_eq!(once.contains("\r\n"), own.contains("\r\n"));
            let more = format!("{once}\n&b {{ }};\n");
            assert!(replace(&more, None).ends_with("&b { };\n"));
        }
        assert_eq!(text(&base, &base, false), None);
        for own in ["", "&a {\r\n};\r\n"] {
            let named = text(&base, &new, true).unwrap();
            assert!(named.contains("code-partition"));
            let program = replace(own, Some(&named));
            assert_eq!(for_bootloader(&program), Some(part.clone()));
            assert_eq!(for_bootloader(own), None);
        }
    }
}
