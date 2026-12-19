//! The breakpoints that the user wants, and what becomes of them on the chip.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use api::{Breakpoint, BreakpointState};
use symbols::Program;

/// One comparator stays free for steps.
const RESERVED: usize = 1;

#[derive(Default)]
pub(crate) struct Breakpoints {
    /// Lines by file. They stay when the chip is disconnected.
    wanted: BTreeMap<PathBuf, BTreeSet<u32>>,
}

/// What to set on the chip.
pub(crate) struct Plan {
    pub breakpoints: Vec<Breakpoint>,
    pub addresses: BTreeSet<u32>,
}

impl Breakpoints {
    pub fn set(&mut self, file: PathBuf, lines: Vec<u32>) {
        if lines.is_empty() {
            self.wanted.remove(&file);
        } else {
            self.wanted.insert(file, lines.into_iter().collect());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Finds the code of all lines. `limit` is the number of comparators of
    /// the connected chip.
    pub fn plan(&self, program: Option<&Program>, limit: Option<usize>) -> Plan {
        let slots = limit.map_or(usize::MAX, |limit| limit.saturating_sub(RESERVED));
        let mut plan = Plan {
            breakpoints: Vec::new(),
            addresses: BTreeSet::new(),
        };
        for (file, lines) in &self.wanted {
            for &line in lines {
                let state = match program {
                    None => BreakpointState::Waiting,
                    Some(program) => match program.resolve_line(file, line) {
                        None => BreakpointState::NoCode,
                        Some(found) => {
                            let mut all = plan.addresses.clone();
                            all.extend(found.addresses);
                            if all.len() > slots {
                                BreakpointState::NoSlot { limit: slots }
                            } else {
                                plan.addresses = all;
                                BreakpointState::Ready { line: found.line }
                            }
                        }
                    },
                };
                plan.breakpoints.push(Breakpoint {
                    file: file.clone(),
                    line,
                    state,
                });
            }
        }
        plan
    }
}
