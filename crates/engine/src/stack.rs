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

/// The SDK of the Raspberry Pi Pico gives each core a stack of its own. Its
/// `__StackLimit` is the end of the heap, with the stack of the second core
/// between, so nothing may be written down to there.
fn of_pico(
    symbol: impl Fn(&str) -> Option<u32>,
    pointer: Option<u32>,
    is_second: bool,
) -> Option<Result<Place>> {
    let place = |top, limit| Place {
        top,
        limit,
        below: "limit of the linker script",
        unsure: false,
    };
    let (top, limit) = (symbol("__StackOneTop")?, symbol("__StackOneBottom")?);
    let is_near = |pointer: u32| pointer <= top && top - pointer <= 2 * (top - limit);
    if pointer.is_some_and(is_near) {
        return Some(Ok(place(top, limit)));
    }
    if is_second {
        return Some(error(
            "the second core uses a stack of the program, and its size is not known",
        ));
    }
    Some(Ok(place(symbol("__StackTop")?, symbol("__StackBottom")?)))
}

fn place(program: &Program, core: &mut Core, halted: bool) -> Result<Place> {
    if core.architecture != Architecture::Arm {
        return error(if halted {
            "no task runs here, so there is no stack to show. Let the program run for a moment"
        } else {
            "halt the program to see the stack of the task that runs"
        });
    }
    let pointer = halted
        .then(|| core.read(probe::Register::MSP))
        .transpose()?;
    let is_second = core.probe.shown_core() > 0;
    if let Some(place) = of_pico(|name| program.symbol(name), pointer, is_second) {
        return place;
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
    let place = place(program, core, halted)?;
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
    let place = place(program, core, true)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cores_of_a_pico_have_their_own_stacks() {
        let symbol = |name: &str| match name {
            "__StackLimit" => Some(0x2004_0000),
            "__StackOneBottom" => Some(0x2004_0800),
            "__StackOneTop" => Some(0x2004_1000),
            "__StackBottom" => Some(0x2004_1800),
            "__StackTop" => Some(0x2004_2000),
            _ => None,
        };
        let find = |pointer, is_second| {
            let place = of_pico(symbol, pointer, is_second).unwrap();
            place.map(|place| (place.limit, place.top)).ok()
        };
        let (first, second) = ((0x2004_1800, 0x2004_2000), (0x2004_0800, 0x2004_1000));
        assert_eq!(find(Some(0x2004_1FF0), false), Some(first));
        assert_eq!(find(None, false), Some(first));
        assert_eq!(find(Some(0x2004_0FF0), true), Some(second));
        assert_eq!(
            find(Some(0x2004_07F0), true),
            Some(second),
            "it is too full"
        );
        assert_eq!(
            find(Some(0x2000_3000), true),
            None,
            "a stack of the program"
        );
        assert!(of_pico(|_| None, None, false).is_none());
    }
}
