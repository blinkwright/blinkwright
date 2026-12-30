//! The breakpoints and watchpoints that the user wants, and what becomes of
//! them on the chip.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use api::{Access, Breakpoint, BreakpointState, LineBreakpoint, Rule, WatchpointStatus};
use probe::{Watchpoint, WatchpointLimits};
use symbols::{Place, Program};

use crate::{
    rules::{Hits, Key, Mark},
    server::ClientId,
};

/// One comparator stays free for steps.
const RESERVED: usize = 1;

/// How many of the comparators of a chip can hold breakpoints.
pub(crate) fn usable(limit: usize) -> usize {
    limit.saturating_sub(RESERVED)
}

/// They stay when the chip is disconnected.
#[derive(Default)]
pub(crate) struct Breakpoints {
    /// Rules by file and line.
    lines: BTreeMap<PathBuf, BTreeMap<u32, Rule>>,
    data: Vec<api::Watchpoint>,
    /// Those that go when their client leaves.
    borrowed: Vec<(ClientId, Mark)>,
}

/// What to set on the chip for the breakpoints.
pub(crate) struct Plan {
    pub breakpoints: Vec<Breakpoint>,
    /// Several lines can lead to the same address.
    pub addresses: BTreeMap<u32, Vec<Mark>>,
}

impl Plan {
    /// A breakpoint that the probe did not set must not look as if it was.
    pub fn refuse(&mut self, refused: &BTreeMap<u32, String>) {
        for (address, why) in refused {
            for mark in self.addresses.remove(address).into_iter().flatten() {
                let is_it = |one: &&mut Breakpoint| matches!(&mark.key, Key::Line(file, line) if *file == one.file && *line == one.line);
                if let Some(one) = self.breakpoints.iter_mut().find(is_it) {
                    one.state = BreakpointState::Wrong { why: why.clone() };
                }
            }
        }
    }
}

/// The same for the watchpoints.
pub(crate) struct DataPlan {
    pub watchpoints: Vec<WatchpointStatus>,
    pub watched: Vec<Watched>,
}

/// A variable that the chip observes.
#[derive(Clone, Debug)]
pub(crate) struct Watched {
    pub mark: Mark,
    pub access: Access,
    pub expression: String,
    pub place: Place,
    pub address: u32,
    pub size: u32,
    /// One unit of the chip covers only sizes such as 4 and 8.
    pub parts: Vec<Watchpoint>,
}

impl Breakpoints {
    /// Returns true if they were different before.
    pub fn set_lines(&mut self, file: PathBuf, lines: Vec<LineBreakpoint>) -> bool {
        let lines = lines.into_iter().map(|wanted| (wanted.line, wanted.rule));
        let lines: BTreeMap<_, _> = lines.collect();
        if lines.is_empty() {
            return self.lines.remove(&file).is_some();
        }
        let changed = self.lines.get(&file) != Some(&lines);
        self.lines.insert(file, lines);
        changed
    }

    /// Returns true if they were different before.
    pub fn set_data(&mut self, watchpoints: Vec<api::Watchpoint>) -> bool {
        let before = std::mem::take(&mut self.data);
        for mut watchpoint in watchpoints {
            watchpoint.expression = watchpoint.expression.trim().into();
            if !self.data.contains(&watchpoint) {
                self.data.push(watchpoint);
            }
        }
        self.data != before
    }

    fn marks(&self) -> Vec<Mark> {
        let lines = self.lines.iter().flat_map(|(file, lines)| {
            lines.iter().map(|(&line, rule)| Mark {
                key: Key::Line(file.clone(), line),
                rule: rule.clone(),
            })
        });
        lines.chain(self.data.iter().map(mark_of)).collect()
    }

    /// Does `change` for a client. What is new then goes with this client if it
    /// `takes` its breakpoints. What another client changes belongs to that one.
    pub fn change_for(
        &mut self,
        client: ClientId,
        takes: bool,
        change: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let before = self.marks();
        let changed = change(self);
        let after = self.marks();
        self.borrowed.retain(|(_, mark)| after.contains(mark));
        if takes {
            let new = after.into_iter().filter(|mark| !before.contains(mark));
            self.borrowed.extend(new.map(|mark| (client, mark)));
        }
        changed
    }

    /// Removes what only this client wanted. Returns true if there was any.
    pub fn leave(&mut self, client: ClientId) -> bool {
        let borrowed = std::mem::take(&mut self.borrowed).into_iter();
        let (gone, kept): (Vec<_>, _) = borrowed.partition(|(owner, _)| *owner == client);
        self.borrowed = kept;
        for (_, mark) in &gone {
            match &mark.key {
                Key::Line(file, line) => {
                    if let Some(lines) = self.lines.get_mut(file) {
                        lines.remove(line);
                    }
                }
                Key::Data(..) => self.data.retain(|data| mark_of(data) != *mark),
            }
        }
        self.lines.retain(|_, lines| !lines.is_empty());
        !gone.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.data.is_empty()
    }

    /// Whether something counts its hits for the user.
    pub fn has_rules(&self) -> bool {
        let mut lines = self.lines.values().flat_map(BTreeMap::values);
        lines.any(|rule| !rule.is_empty()) || self.data.iter().any(|data| !data.rule.is_empty())
    }

    /// Finds the code of all lines. `limit` is the number of comparators of
    /// the connected chip.
    pub fn plan(&self, program: Option<&Program>, limit: Option<usize>, hits: &Hits) -> Plan {
        let slots = limit.map_or(usize::MAX, usable);
        let mut plan = Plan {
            breakpoints: Vec::new(),
            addresses: BTreeMap::new(),
        };
        for (file, lines) in &self.lines {
            for (&line, rule) in lines {
                let mark = Mark {
                    key: Key::Line(file.clone(), line),
                    rule: rule.clone(),
                };
                plan.breakpoints.push(Breakpoint {
                    file: file.clone(),
                    line,
                    rule: rule.clone(),
                    hits: hits.get(&mark).copied().unwrap_or(0),
                    state: match program {
                        None => BreakpointState::Waiting,
                        Some(program) => plan.addresses.place(program, mark, slots),
                    },
                });
            }
        }
        plan
    }

    pub fn plan_data(
        &self,
        program: &Program,
        limits: Option<WatchpointLimits>,
        hits: &Hits,
    ) -> DataPlan {
        let mut plan = DataPlan {
            watchpoints: Vec::new(),
            watched: Vec::new(),
        };
        let mut free = limits.map_or(usize::MAX, |limits| limits.count);
        for wanted in &self.data {
            let mark = mark_of(wanted);
            let size = limits.map_or(4, |limits| limits.size);
            let hits = hits.get(&mark).copied().unwrap_or(0);
            let state = match watched(program, wanted, mark, size) {
                // The names are not known yet.
                Err(_) if !program.has_debug_information() => BreakpointState::Waiting,
                Err(error) => BreakpointState::Wrong {
                    why: error.to_string(),
                },
                Ok(watched) if watched.parts.len() > free => BreakpointState::NoSlot {
                    limit: limits.map_or(0, |limits| limits.count),
                },
                Ok(watched) => {
                    free -= watched.parts.len();
                    plan.watched.push(watched);
                    BreakpointState::Ready { line: 0 }
                }
            };
            plan.watchpoints.push(WatchpointStatus {
                watchpoint: wanted.clone(),
                hits,
                state,
            });
        }
        plan
    }
}

fn mark_of(data: &api::Watchpoint) -> Mark {
    Mark {
        key: Key::Data(data.expression.clone(), data.access),
        rule: data.rule.clone(),
    }
}

trait Addresses {
    fn place(&mut self, program: &Program, mark: Mark, slots: usize) -> BreakpointState;
}

impl Addresses for BTreeMap<u32, Vec<Mark>> {
    fn place(&mut self, program: &Program, mark: Mark, slots: usize) -> BreakpointState {
        let Key::Line(file, line) = &mark.key else {
            unreachable!("only lines have code");
        };
        let Some(found) = program.resolve_line(file, *line) else {
            return BreakpointState::NoCode;
        };
        if let Err(error) = check(program, &mark.rule, Some(found.addresses[0])) {
            return BreakpointState::Wrong {
                why: error.to_string(),
            };
        }
        let new: BTreeSet<u32> = found.addresses.iter().copied().collect();
        let new = new.iter().filter(|address| !self.contains_key(address));
        if self.len() + new.count() > slots {
            return BreakpointState::NoSlot { limit: slots };
        }
        for address in found.addresses {
            self.entry(address).or_default().push(mark.clone());
        }
        BreakpointState::Ready { line: found.line }
    }
}

fn check(program: &Program, rule: &Rule, address: Option<u32>) -> symbols::Result<()> {
    if !rule.condition.is_empty() {
        program.check_condition(&rule.condition, address)?;
    }
    program.check_message(&rule.message, address)
}

fn watched(
    program: &Program,
    wanted: &api::Watchpoint,
    mark: Mark,
    largest: u32,
) -> symbols::Result<Watched> {
    let place = program.fixed_place(&wanted.expression)?;
    check(program, &wanted.rule, None)?;
    let address = place.address().expect("fixed places have an address");
    let size = program.size_of(&place).max(1);
    let access = match wanted.access {
        Access::Change | Access::Write => probe::Access::Write,
        Access::Read => probe::Access::Read,
        Access::Any => probe::Access::Any,
    };
    let parts = split(address, size, largest);
    let parts = parts.into_iter().map(|(address, size)| Watchpoint {
        address,
        size,
        access,
    });
    Ok(Watched {
        access: wanted.access,
        expression: wanted.expression.clone(),
        address,
        size,
        parts: parts.collect(),
        place,
        mark,
    })
}

/// Parts whose size is a power of two, at a multiple of it.
fn split(address: u32, size: u32, largest: u32) -> Vec<(u32, u32)> {
    /// No chip has so many units.
    const MOST: usize = 32;
    let (mut address, mut left) = (address, size);
    let mut parts = Vec::new();
    while left > 0 && parts.len() < MOST {
        let aligned = 1 << address.trailing_zeros().min(31);
        let part = largest.min(aligned).min(1 << left.ilog2());
        parts.push((address, part));
        address = address.wrapping_add(part);
        left -= part;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{Breakpoints, split};
    use api::{LineBreakpoint, Rule};

    fn lines(numbers: &[u32]) -> Vec<LineBreakpoint> {
        let rule = Rule::default();
        let line = |&line| LineBreakpoint {
            line,
            rule: rule.clone(),
        };
        numbers.iter().map(line).collect()
    }

    #[test]
    fn a_client_takes_only_its_own_breakpoints() {
        let mut all = Breakpoints::default();
        let set = |all: &mut Breakpoints, client, takes, numbers: &[u32]| {
            all.change_for(client, takes, |all| {
                all.set_lines("main.c".into(), lines(numbers))
            })
        };
        set(&mut all, 1, false, &[10]);
        set(&mut all, 2, true, &[10, 20, 30]);
        // The window sends all lines of the file and has removed one.
        set(&mut all, 1, false, &[10, 20, 40]);
        assert!(!all.leave(1));
        assert!(all.leave(2));
        let left: Vec<_> = all.lines.values().flat_map(|lines| lines.keys()).collect();
        assert_eq!(left, [&10, &40]);
        assert!(!all.leave(2));
    }

    #[test]
    fn covers_variables_with_few_units() {
        assert_eq!(split(0x2000_0010, 4, 4), [(0x2000_0010, 4)]);
        assert_eq!(split(0x2000_0010, 16, 1 << 15), [(0x2000_0010, 16)]);
        assert_eq!(
            split(0x2000_0002, 6, 1 << 15),
            [(0x2000_0002, 2), (0x2000_0004, 4)]
        );
        assert_eq!(split(0x2000_0000, 12, 4).len(), 3);
        assert_eq!(split(0x2000_0001, 1 << 20, 4).len(), 32);
    }
}
