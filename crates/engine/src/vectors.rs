//! The table with the start of the stack and the functions of the interrupts.

use symbols::Program;

use crate::core::Core;

const VTOR: u32 = 0xE000_ED08;
const RAM: std::ops::Range<u32> = 0x1000_0000..0x4000_0000;

/// The table of the program. The register of an Arm core can point to that of
/// something else: a SoftDevice of Nordic keeps its own, and calls the
/// interrupts of the program from there.
pub(crate) fn address(program: &Program, core: &mut Core) -> u32 {
    let current = core.word(VTOR).unwrap_or(0);
    choose(current, program.sections())
}

fn choose(current: u32, sections: &[(u32, Vec<u8>)]) -> u32 {
    let has = |(start, content): &&(u32, Vec<u8>)| {
        current
            .checked_sub(*start)
            .is_some_and(|at| (at as usize) < content.len())
    };
    // A program can also have copied its table into the RAM.
    if RAM.contains(&current) || sections.iter().any(|one| has(&one)) {
        return current;
    }
    let first = sections.iter().min_by_key(|(start, _)| *start);
    let own = first.filter(|(start, content)| {
        let word = |at: usize| Some(u32::from_le_bytes(*content.get(at..)?.first_chunk()?));
        let (stack, reset) = (word(0), word(4));
        // An odd address stands for Thumb code. It can be in the next section.
        stack.is_some_and(|stack| RAM.contains(&stack) && stack.is_multiple_of(4))
            && reset.is_some_and(|reset| reset & 1 == 1 && reset > *start)
    });
    own.map_or(current, |(start, _)| *start)
}

#[cfg(test)]
mod tests {
    use super::choose;

    fn table(start: u32, stack: u32, reset: u32) -> (u32, Vec<u8>) {
        let words = [stack, reset, 0, 0];
        (
            start,
            words.iter().flat_map(|word| word.to_le_bytes()).collect(),
        )
    }

    #[test]
    fn finds_the_table_above_a_softdevice() {
        let program = [table(0x0002_6000, 0x2001_0000, 0x0002_6101)];
        assert_eq!(choose(0, &program), 0x0002_6000);
        // It has started the program without a SoftDevice.
        assert_eq!(choose(0x0002_6000, &program), 0x0002_6000);
        // A copy in the RAM.
        assert_eq!(choose(0x2000_0000, &program), 0x2000_0000);
        // Something that is no table.
        assert_eq!(choose(0, &[table(0x0002_6000, 7, 8)]), 0);
        assert_eq!(choose(0, &[]), 0);
    }
}
