//! The heaps of FreeRTOS and of the C library newlib, read from their own
//! variables. Nothing must be added to the program.
//!
//! The blocks of a heap lie next to each other, and each begins with its size.
//! So a walk from the first to the last finds them all, and also the place
//! where a program has written past the end of its block.

use std::collections::{HashMap, HashSet};

use api::{Heap, HeapBlock, HeapProblem, Heaps, ObjectKind, Thread};
use probe::Architecture;
use symbols::Program;

use crate::{
    Result,
    core::Core,
    error,
    threads::{self, Reader},
};

/// More make the reply too long.
const MOST_BLOCKS: usize = 4096;
/// More are the sign of damaged memory.
const MOST_STEPS: usize = 200_000;
/// In the size of a block of FreeRTOS that is in use.
const FREERTOS_USED: u32 = 1 << 31;
/// Two numbers, before they are made larger to fit the alignment.
const FREERTOS_HEADER: u32 = 8;
const NEWLIB_ALIGNMENT: u32 = 8;
/// No heap of a microcontroller is larger.
const LARGEST: u32 = 64 * 1024 * 1024;

type Read = fn(&mut Reader) -> Option<Heap>;

/// A variable that only programs with this heap have, and how to read it.
const KNOWN: [(&str, Read); 5] = [
    ("xNextFreeByte", freertos_1),
    ("pxEnd", freertos_4_or_5),
    ("ucHeap", freertos_2),
    ("__malloc_sbrk_start", newlib_nano),
    ("__malloc_av_", newlib),
];

pub(crate) fn is_known(program: &Program) -> bool {
    let mut names = KNOWN.iter().map(|(name, _)| name);
    names.any(|name| program.symbol(name).is_some())
}

/// The core must be halted. `threads` own a part of the blocks.
pub(crate) fn read(program: &Program, threads: &[Thread], core: &mut Core) -> Result<Heaps> {
    if !is_known(program) {
        return error(
            "the program has no heap that Blinkwright knows, \
             which are those of FreeRTOS and newlib",
        );
    }
    let mut heaps: Vec<Heap> = Vec::new();
    let reader = &mut Reader::new(program, core);
    for (name, read) in KNOWN {
        let is_freertos = |heap: &Heap| heap.name.starts_with("FreeRTOS");
        // Every heap of FreeRTOS but the fifth has `ucHeap`.
        if name == "ucHeap" && heaps.iter().any(is_freertos) {
            continue;
        }
        if program.symbol(name).is_some() {
            heaps.extend(read(reader));
        }
    }
    if heaps.is_empty() {
        return error("the variables of the heap cannot be read");
    }
    let owners = owners(program, threads, reader.core);
    for block in heaps.iter_mut().flat_map(|heap| &mut heap.blocks) {
        if block.used {
            block.owner = owners.get(&block.address).cloned();
        }
    }
    Ok(Heaps { heaps })
}

/// Who has the memory at an address.
fn owners(program: &Program, threads: &[Thread], core: &mut Core) -> HashMap<u32, String> {
    let mut owners = HashMap::new();
    for thread in threads {
        if let Some(stack) = thread.stack {
            owners.insert(stack.start, format!("stack of {}", thread.name));
        }
        owners.insert(thread.id, format!("task {}", thread.name));
    }
    let objects = threads::objects(program, core).map(|list| list.objects);
    for object in objects.unwrap_or_default() {
        let kind = match object.kind {
            ObjectKind::Events => "events",
            kind => kind.text(),
        };
        let name = object
            .name
            .map_or_else(String::new, |name| format!(" {name}"));
        owners
            .entry(object.id)
            .or_insert_with(|| format!("{kind}{name}"));
    }
    let reader = &mut Reader::new(program, core);
    for variable in program.statics() {
        if variable.size == 4
            && let Some(address) = reader.word(variable.address)
            && address != 0
        {
            owners.entry(address).or_insert(variable.name);
        }
    }
    owners
}

/// Collects blocks and adds up their bytes.
#[derive(Default)]
struct Walk {
    heap: Heap,
    /// Where the last block began for the program.
    last: Option<u32>,
}

impl Walk {
    fn new(name: &str, start: u32) -> Self {
        let heap = Heap {
            name: name.into(),
            start,
            ..Heap::default()
        };
        Self { heap, last: None }
    }

    fn add(&mut self, address: u32, size: u32, used: bool) {
        let heap = &mut self.heap;
        heap.size = heap.size.saturating_add(size);
        if used {
            heap.used = heap.used.saturating_add(size);
        } else {
            heap.free = heap.free.saturating_add(size);
            heap.largest_free = heap.largest_free.max(size);
        }
        if heap.blocks.len() < MOST_BLOCKS {
            heap.blocks.push(HeapBlock {
                address,
                size,
                used,
                owner: None,
            });
        } else {
            heap.more_blocks += 1;
        }
        self.last = Some(address);
    }

    fn damaged(&mut self, address: u32) {
        self.heap.problem = Some(HeapProblem::Damaged {
            address,
            before: self.last,
        });
    }
}

type Word<'a> = &'a mut dyn FnMut(u32) -> Option<u32>;

/// What FreeRTOS aligns memory to, and with that the size of the part before
/// each block.
fn alignment(reader: &Reader) -> u32 {
    match reader.core.architecture {
        Architecture::Arm => 8,
        _ => 16,
    }
}

/// Never gives anything back.
fn freertos_1(reader: &mut Reader) -> Option<Heap> {
    let (start, size) = array(reader)?;
    let next = reader.unsigned("xNextFreeByte")?.min(size);
    let mut walk = Walk::new("FreeRTOS heap_1", start);
    if next > 0 {
        walk.add(start, next, true);
    }
    if next < size {
        walk.add(start + next, size - next, false);
    }
    Some(walk.heap)
}

/// The aligned part of the array that is the heap.
fn array(reader: &mut Reader) -> Option<(u32, u32)> {
    let address = reader.address("ucHeap")?;
    let size = reader.size("ucHeap")?;
    let start = address.checked_next_multiple_of(alignment(reader))?;
    Some((start, size.checked_sub(start - address)?))
}

/// Never joins free blocks. Older versions do not mark the used ones, so a
/// block is free if it is in the list.
fn freertos_2(reader: &mut Reader) -> Option<Heap> {
    let (start, size) = array(reader)?;
    let align = alignment(reader);
    let size = (size - align.min(size)) / align * align;
    let mut walk = Walk::new("FreeRTOS heap_2", start);
    if reader.unsigned("xHeapHasBeenInitialised") == Some(0) {
        walk.add(start + align, size, false);
        return Some(walk.heap);
    }
    let end = reader.address("xEnd")?;
    let first = reader.unsigned("xStart.pxNextFreeBlock")?;
    let free = free_blocks(first, end, 0, &mut |at| reader.word(at));
    walk_freertos(
        &mut walk,
        start..start + size,
        align,
        Some(&free),
        &mut |at| reader.word(at),
    );
    Some(walk.heap)
}

fn freertos_4_or_5(reader: &mut Reader) -> Option<Heap> {
    let end = reader.unsigned("pxEnd")?;
    let align = alignment(reader);
    let is_4 = reader.program.symbol("ucHeap").is_some();
    let name = if is_4 {
        "FreeRTOS heap_4"
    } else {
        "FreeRTOS heap_5"
    };
    let mut heap = if is_4 {
        let (start, size) = array(reader)?;
        let mut walk = Walk::new(name, start);
        if end == 0 {
            // It is prepared when the first memory is taken.
            walk.add(start + align, size, false);
            return Some(walk.heap);
        }
        walk_freertos(&mut walk, start..end, align, None, &mut |at| {
            reader.word(at)
        });
        walk.heap
    } else {
        heap_5(name, end, align, reader)?
    };
    heap.lowest_free = reader.unsigned("xMinimumEverFreeBytesRemaining");
    heap.taken = reader.unsigned("xNumberOfSuccessfulAllocations");
    heap.given_back = reader.unsigned("xNumberOfSuccessfulFrees");
    Some(heap)
}

/// The heap in several places. Only the program itself knows them.
fn heap_5(name: &str, end: u32, align: u32, reader: &mut Reader) -> Option<Heap> {
    if end == 0 {
        return Some(Walk::new(name, 0).heap);
    }
    let regions = regions(end, align, reader);
    if let Some(first) = regions.first() {
        let mut walk = Walk::new(name, first.start);
        for region in regions {
            walk_freertos(&mut walk, region, align, None, &mut |at| reader.word(at));
            if walk.heap.problem.is_some() {
                break;
            }
        }
        return Some(walk.heap);
    }
    // The addresses can be mixed with a number against attacks.
    let mix = reader.unsigned("xHeapCanary").unwrap_or(0);
    let first = reader.unsigned("xStart.pxNextFreeBlock")? ^ mix;
    let mut free: Vec<_> = free_blocks(first, end, mix, &mut |at| reader.word(at))
        .into_iter()
        .collect();
    free.sort_unstable();
    let mut walk = Walk::new(name, free.first().copied().unwrap_or(0));
    for at in free {
        let size = reader.word(at + 4)?;
        // The end of each place is in the list too.
        if size > 0 {
            walk.add(at + align, size, false);
        }
    }
    walk.heap.problem = Some(HeapProblem::OnlyFree);
    Some(walk.heap)
}

/// The places from the table that the program gives to
/// `vPortDefineHeapRegions`, if it is the one that was used.
fn regions(end: u32, align: u32, reader: &mut Reader) -> Vec<std::ops::Range<u32>> {
    for table in reader.program.statics() {
        if !table.type_name.contains("HeapRegion") || table.type_name.contains('*') {
            continue;
        }
        let mut regions = Vec::new();
        for index in 0..table.size / 8 {
            let entry = table.address + index * 8;
            let (Some(start), Some(size)) = (reader.word(entry), reader.word(entry + 4)) else {
                break;
            };
            if size == 0 {
                break;
            }
            let from = start.next_multiple_of(align);
            let Some(to) = start
                .checked_add(size)
                .filter(|to| to - from.min(*to) > align)
            else {
                break;
            };
            regions.push(from..(to - align) / align * align);
        }
        if regions.last().is_some_and(|last| last.end == end) {
            return regions;
        }
    }
    Vec::new()
}

/// Addresses of the blocks in a list, without its end.
fn free_blocks(first: u32, end: u32, mix: u32, word: Word) -> HashSet<u32> {
    let mut found = HashSet::new();
    let mut at = first;
    while at != end && at != 0 && found.len() < MOST_STEPS && found.insert(at) {
        match word(at) {
            Some(next) => at = next ^ mix,
            None => break,
        }
    }
    found
}

/// `free` is needed for blocks that do not tell whether they are used.
fn walk_freertos(
    walk: &mut Walk,
    range: std::ops::Range<u32>,
    align: u32,
    free: Option<&HashSet<u32>>,
    word: Word,
) {
    let header = FREERTOS_HEADER.next_multiple_of(align);
    let mut at = range.start;
    for _ in 0..MOST_STEPS {
        if at >= range.end {
            return;
        }
        let Some(content) = word(at + 4) else {
            return walk.damaged(at);
        };
        let size = content & !FREERTOS_USED;
        if size < header || !size.is_multiple_of(align) || size > range.end - at {
            return walk.damaged(at);
        }
        let used = match free {
            Some(free) => !free.contains(&at),
            None => content & FREERTOS_USED != 0,
        };
        walk.add(at + header, size, used);
        at += size;
    }
}

/// The small one of `--specs=nano.specs`.
fn newlib_nano(reader: &mut Reader) -> Option<Heap> {
    let variable = |name| reader.program.symbol(name);
    let start = variable("__malloc_sbrk_start")?;
    let list = variable("__malloc_free_list")?;
    let start = reader.word(start)?;
    let first = reader.word(list)?;
    let mut walk = Walk::new("newlib-nano", start);
    walk.heap.grows = true;
    if start == 0 {
        return Some(walk.heap);
    }
    // The address of the next free block follows after the size.
    let free = free_blocks(first, 0, 0, &mut |at| reader.word(at + 4));
    let Some(end) = end_of_sbrk(start, reader) else {
        return Some(only_free(walk, free, reader));
    };
    walk_nano(
        &mut walk,
        start.next_multiple_of(4)..end,
        &free,
        &mut |at| reader.word(at),
    );
    Some(walk.heap)
}

fn only_free(mut walk: Walk, free: HashSet<u32>, reader: &mut Reader) -> Heap {
    let mut free: Vec<_> = free.into_iter().collect();
    free.sort_unstable();
    for at in free {
        let size = reader.word(at).unwrap_or(0);
        walk.add((at + 4).next_multiple_of(NEWLIB_ALIGNMENT), size, false);
    }
    walk.heap.problem = Some(HeapProblem::OnlyFree);
    walk.heap
}

/// How far the heap has grown. Its end is in a variable of `_sbrk`.
fn end_of_sbrk(start: u32, reader: &mut Reader) -> Option<u32> {
    let variables = reader.program.symbols_with("heap_end");
    let values = variables.into_iter().filter_map(|at| reader.word(at));
    let fits = |end: &u32| *end > start && end - start <= LARGEST;
    values.filter(fits).min()
}

fn walk_nano(walk: &mut Walk, range: std::ops::Range<u32>, free: &HashSet<u32>, word: Word) {
    const SMALLEST: u32 = 12;
    let mut at = range.start;
    for _ in 0..MOST_STEPS {
        if at >= range.end {
            return;
        }
        let size = word(at).unwrap_or(0);
        if size < SMALLEST || !size.is_multiple_of(4) || size > range.end - at {
            return walk.damaged(at);
        }
        let address = (at + 4).next_multiple_of(NEWLIB_ALIGNMENT);
        walk.add(address, size, !free.contains(&at));
        at += size;
    }
}

/// The large one, which is `malloc` of Doug Lea.
fn newlib(reader: &mut Reader) -> Option<Heap> {
    let lists = reader.program.symbol("__malloc_av_")?;
    let base = reader.program.symbol("__malloc_sbrk_base")?;
    let base = reader.word(base)?;
    let mut walk = Walk::new("newlib", base);
    walk.heap.grows = true;
    // Before the first use it is -1.
    if base == 0 || base == u32::MAX {
        walk.heap.start = 0;
        return Some(walk.heap);
    }
    let top = reader.word(lists + 8)?;
    let start = (base + 8).next_multiple_of(NEWLIB_ALIGNMENT) - 8;
    walk_newlib(&mut walk, start, top, &mut |at| reader.word(at));
    Some(walk.heap)
}

/// The last block is `top`, which is free and grows.
fn walk_newlib(walk: &mut Walk, start: u32, top: u32, word: Word) {
    const HEADER: u32 = 8;
    const SMALLEST: u32 = 16;
    /// Left where someone else has taken memory from `_sbrk`.
    const FENCE: u32 = 4;
    let mut at = start;
    for _ in 0..MOST_STEPS {
        let size = word(at.saturating_add(4)).unwrap_or(0) & !3;
        if at == top {
            // Smaller only while it has never grown.
            if size > 0 {
                walk.add(at + HEADER, size, false);
            }
            return;
        }
        let is_whole = size >= SMALLEST && size.is_multiple_of(8);
        let next = at.saturating_add(size);
        if at > top || next > top || !(is_whole || size == FENCE) {
            return walk.damaged(at);
        }
        if is_whole {
            // Each block tells whether the one before it is used.
            let used = word(next + 4).unwrap_or(0) & 1 != 0;
            walk.add(at + HEADER, size, used);
        }
        at = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(start: u32, words: &[u32]) -> impl FnMut(u32) -> Option<u32> {
        let words = words.to_vec();
        move |at| words.get((at.checked_sub(start)? / 4) as usize).copied()
    }

    fn shown(walk: &Walk) -> Vec<(u32, u32, bool)> {
        let blocks = walk.heap.blocks.iter();
        blocks
            .map(|one| (one.address, one.size, one.used))
            .collect()
    }

    #[test]
    fn finds_the_block_that_was_written_past_its_end() {
        let used = |size| FREERTOS_USED | size;
        let good = [0, used(16), 1, 2, 64, 16, 0, 0, 0, used(16), 3, 4];
        let mut walk = Walk::default();
        walk_freertos(&mut walk, 64..112, 8, None, &mut words(64, &good));
        assert_eq!(
            shown(&walk),
            [(72, 16, true), (88, 16, false), (104, 16, true)]
        );
        assert_eq!((walk.heap.used, walk.heap.free), (32, 16));
        assert_eq!(walk.heap.problem, None);

        let mut bad = good;
        bad[5] = 0x4141_4141;
        let mut walk = Walk::default();
        walk_freertos(&mut walk, 64..112, 8, None, &mut words(64, &bad));
        let problem = HeapProblem::Damaged {
            address: 80,
            before: Some(72),
        };
        assert_eq!(walk.heap.problem, Some(problem));
    }

    #[test]
    fn a_list_that_leads_back_to_itself_ends() {
        let mut memory = words(64, &[72, 8, 64, 8]);
        assert_eq!(free_blocks(64, 0, 0, &mut memory).len(), 2);
    }

    #[test]
    fn tells_how_much_is_in_small_pieces() {
        let mut walk = Walk::default();
        assert_eq!(walk.heap.fragmentation(), 0);
        walk.add(0, 300, false);
        walk.add(0, 100, false);
        assert_eq!(walk.heap.fragmentation(), 25);
    }
}
