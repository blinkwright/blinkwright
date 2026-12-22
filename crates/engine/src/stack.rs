//! How much of the stack the program uses, and how much it has used at most.
//!
//! Nothing in the chip remembers the highest use. So the free part is filled
//! with a pattern on request, and later the lowest changed word tells it.

use api::StackUse;
use probe::Architecture;
use symbols::Program;

use crate::{Result, core::Core, error, vectors};

const PATTERN: u32 = 0xA5C3_5A3C;
const PART: u32 = 4096;
/// Names that linker scripts give to the lowest address of the stack.
const LIMITS: [&str; 5] = [
    "__StackLimit",
    "__stack_limit",
    "__stack_limit__",
    "_sstack",
    "_stack_bottom",
];

/// Names for the end of the variables. A program without any has no section that
/// tells it.
const ENDS: [&str; 5] = ["_bss_end", "_ebss", "__bss_end__", "__bss_end", "_end"];

/// The part of the stack that was filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Painted {
    limit: u32,
    top: u32,
}

/// The stack of `main` and of the interrupts.
struct Place {
    top: u32,
    limit: u32,
    /// What lies below.
    below: &'static str,
    /// Below is a heap, and nobody knows how far it reaches.
    unsure: bool,
}

fn place(program: &Program, core: &mut Core) -> Result<Place> {
    if core.architecture != Architecture::Arm {
        return error("halt the program to see the stack of the task that runs");
    }
    let vectors = vectors::address(program, core);
    let top = core.word(vectors)?;
    if !(0x1000_0000..0x4000_0000).contains(&top) {
        return error("the program on the chip has no valid start of the stack");
    }
    let place = |limit, below, unsure| Place {
        top,
        limit,
        below,
        unsure,
    };
    let fits = |limit: &u32| *limit < top && top - limit <= 0x0100_0000;
    let named = LIMITS.iter().find_map(|name| program.symbol(name));
    if let Some(limit) = named.filter(fits) {
        return Ok(place(limit, "limit of the linker script", false));
    }
    let named = || ENDS.iter().find_map(|name| program.symbol(name));
    let Some(end) = program.data_end(top).or_else(named).filter(fits) else {
        return error("the program does not say how large the stack is");
    };
    // The heap grows towards the stack. Its end is in a variable of `_sbrk`.
    let heap = program.symbols_with("heap_end");
    for address in heap {
        if let Ok(value) = core.word(address)
            && value >= end
            && fits(&value)
        {
            return Ok(place(value, "heap", false));
        }
    }
    let has_heap = program.symbol("_sbrk").is_some() || program.symbol("_malloc_r").is_some();
    Ok(place(end, "variables", has_heap))
}

pub(crate) fn look(
    program: &Program,
    core: &mut Core,
    halted: bool,
    painted: Option<Painted>,
) -> Result<StackUse> {
    let place = place(program, core)?;
    let pointer = if halted {
        Some(core.read(probe::Register::MSP)?)
    } else {
        None
    };
    let highest = match painted {
        // The heap can have grown into the pattern meanwhile.
        Some(painted) if painted.top == place.top => {
            let lowest = lowest_use(core, painted.limit.max(place.limit), place.top)?;
            Some(place.top - lowest)
        }
        _ => None,
    };
    Ok(StackUse {
        thread: None,
        top: place.top,
        limit: place.limit,
        below: place.below.into(),
        used: pointer.map(|pointer| place.top.saturating_sub(pointer)),
        overflow: pointer.is_some_and(|pointer| pointer < place.limit),
        highest,
    })
}

/// Fills the free part of the stack. The core must be halted.
pub(crate) fn paint(program: &Program, core: &mut Core) -> Result<Painted> {
    let place = place(program, core)?;
    if place.unsure {
        return error(
            "the program has a heap below the stack, and its end is not known. Define \
             `__StackLimit` in the linker script to measure the stack",
        );
    }
    let pointer = core.read(probe::Register::MSP)?;
    if pointer < place.limit || pointer > place.top {
        return error("the stack pointer is outside the stack");
    }
    let start = place.limit.next_multiple_of(4);
    let pattern = PATTERN.to_le_bytes().repeat((PART / 4) as usize);
    let mut address = start;
    while address < pointer & !3 {
        let length = PART.min((pointer & !3) - address);
        core.probe
            .write_memory(address, &pattern[..length as usize])?;
        address += length;
    }
    Ok(Painted {
        limit: start,
        top: place.top,
    })
}

/// The first word from below that has lost the pattern.
fn lowest_use(core: &mut Core, limit: u32, top: u32) -> Result<u32> {
    let mut address = limit.next_multiple_of(4);
    while address < top {
        let mut data = vec![0; PART.min(top - address) as usize];
        core.read_memory(address, &mut data)?;
        let words = data.as_chunks::<4>().0;
        let used = words
            .iter()
            .position(|word| u32::from_le_bytes(*word) != PATTERN);
        if let Some(index) = used {
            return Ok(address + index as u32 * 4);
        }
        address += data.len() as u32;
    }
    Ok(top)
}
