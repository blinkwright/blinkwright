//! Every access of the program to some variables, as the chip tells them over
//! its SWO pin while it runs: when, by which instruction, and the value.

use std::{collections::VecDeque, mem};

use api::{Access, AccessEntry, AccessLog, Lane, LoggedVariable, Point};
use probe::Watchpoint;
use symbols::{Context, Format, Place, Program};

use crate::{Error, Result, error, timeline::View};

/// The oldest ones are forgotten.
const MOST: usize = 100_000;
/// One packet of the chip carries so many bytes.
const LARGEST: u32 = 4;
/// Units of the chip that can exist in a packet.
const UNITS: usize = 4;

#[derive(Clone, Debug)]
pub(crate) struct Variable {
    expression: String,
    place: Place,
    size: u32,
    pub part: Watchpoint,
}

/// Finds the variables, or tells which one cannot be recorded.
pub(crate) fn variables(
    program: &Program,
    expressions: &[String],
    access: Access,
) -> Result<Vec<Variable>> {
    if expressions.is_empty() {
        return error("name at least one variable");
    }
    let access = match access {
        Access::Change | Access::Write => probe::Access::Write,
        Access::Read => probe::Access::Read,
        Access::Any => probe::Access::Any,
    };
    let variable = |expression: &String| {
        let place = program.fixed_place(expression);
        let place = place.map_err(|why| Error(format!("{expression}: {why}")))?;
        let address = place.address().expect("fixed places have an address");
        let size = program.size_of(&place);
        let is_number = program.number_in(&place, &vec![0; size as usize]).is_some();
        let fits = size.is_power_of_two() && size <= LARGEST && address.is_multiple_of(size);
        if !is_number || !fits {
            return error(format!(
                "{expression}: only numbers of 1, 2 or 4 bytes can be recorded. Choose one \
                 member or element of a larger variable"
            ));
        }
        let part = Watchpoint {
            address,
            size,
            access,
        };
        Ok(Variable {
            expression: expression.clone(),
            place,
            size,
            part,
        })
    };
    expressions.iter().map(variable).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    cycles: u64,
    variable: usize,
    written: bool,
    bytes: [u8; 4],
    length: u8,
    /// The instruction.
    place: Option<u32>,
}

/// What has arrived so far.
#[derive(Default)]
pub(crate) struct Log {
    variables: Vec<Variable>,
    /// The variable that each unit of the chip observes.
    units: [Option<usize>; UNITS],
    places: [Option<u32>; UNITS],
    /// Their time comes with a later packet.
    waiting: Vec<Entry>,
    entries: VecDeque<Entry>,
    counts: Vec<(u32, u32)>,
    /// This one tells the task that runs.
    task: Option<usize>,
}

impl Log {
    pub fn new(variables: Vec<Variable>, units: &[usize]) -> Self {
        let mut log = Self {
            counts: vec![(0, 0); variables.len()],
            variables,
            ..Self::default()
        };
        for (variable, unit) in units.iter().enumerate() {
            if let Some(slot) = log.units.get_mut(*unit) {
                *slot = Some(variable);
            }
        }
        log
    }

    /// The last variable is the one with the task that runs.
    pub fn with_task(mut self) -> Self {
        self.task = self.variables.len().checked_sub(1);
        self
    }

    /// The instruction arrives before the value.
    pub fn place(&mut self, unit: u8, place: u32) {
        self.places[usize::from(unit) % UNITS] = Some(place);
    }

    pub fn access(&mut self, unit: u8, written: bool, bytes: [u8; 4], length: u8) {
        let unit = usize::from(unit) % UNITS;
        let place = self.places[unit].take();
        let Some(variable) = self.units[unit] else {
            return;
        };
        // Something that was still on its way from an earlier recording.
        let foreign = match self.variables[variable].part.access {
            probe::Access::Any => false,
            probe::Access::Read => written,
            probe::Access::Write => !written,
        };
        if foreign {
            return;
        }
        let count = &mut self.counts[variable];
        *(if written { &mut count.1 } else { &mut count.0 }) += 1;
        if self.waiting.len() < MOST {
            self.waiting.push(Entry {
                cycles: 0,
                variable,
                written,
                bytes,
                length,
                place,
            });
        }
    }

    /// Returns the tasks that the system has chosen meanwhile.
    pub fn time(&mut self, cycles: u64) -> Vec<u32> {
        let mut tasks = Vec::new();
        for entry in mem::take(&mut self.waiting) {
            if self.task == Some(entry.variable) {
                tasks.push(u32::from_le_bytes(entry.bytes));
                continue;
            }
            if self.entries.len() == MOST {
                self.entries.pop_front();
            }
            self.entries.push_back(Entry { cycles, ..entry });
        }
        tasks
    }

    /// What was written in a part of the time, for each variable.
    pub fn lanes(&self, program: &Program, view: &View) -> Vec<Lane> {
        let variables = self.variables.iter().enumerate();
        let variables = variables.filter(|(index, _)| self.task != Some(*index));
        let first = self
            .entries
            .partition_point(|entry| entry.cycles < view.time.start);
        let end = self
            .entries
            .partition_point(|entry| entry.cycles < view.time.end);
        let lane = |(index, variable): (usize, &Variable)| {
            let entries = self.entries.range(first..end.max(first));
            let entries = entries.filter(|entry| entry.variable == index);
            let points = entries.map(|entry| {
                let (text, number) = variable.value(program, entry);
                let at = view.seconds(entry.cycles);
                (entry.cycles, Point { at, text, number })
            });
            view.values(variable.expression.clone(), points.collect())
        };
        variables.map(lane).collect()
    }

    /// Before this, something is forgotten.
    pub fn oldest(&self) -> u64 {
        let full = self.entries.len() == MOST;
        let first = self.entries.front().filter(|_| full);
        first.map_or(0, |entry| entry.cycles)
    }

    /// Packets are missing, so an instruction could belong to another value.
    pub fn gap(&mut self) {
        self.places = [None; UNITS];
    }

    /// The last entries, the oldest one first.
    pub fn report(&self, program: &Program, clock: u32, most: usize) -> AccessLog {
        let second = f64::from(clock.max(1));
        let start = self.entries.len().saturating_sub(most);
        let entries = self.entries.range(start..).map(|entry| {
            let variable = &self.variables[entry.variable];
            let (value, number) = variable.value(program, entry);
            let location = entry.place.and_then(|place| program.location(place));
            AccessEntry {
                seconds: entry.cycles as f64 / second,
                variable: variable.expression.clone(),
                written: entry.written,
                value,
                number,
                function: entry
                    .place
                    .and_then(|place| program.function_name(place))
                    .map(str::to_owned),
                location,
            }
        });
        let variables = self.variables.iter().zip(&self.counts);
        AccessLog {
            entries: entries.collect(),
            variables: variables
                .map(|(variable, (reads, writes))| LoggedVariable {
                    expression: variable.expression.clone(),
                    reads: *reads,
                    writes: *writes,
                })
                .collect(),
            ..AccessLog::default()
        }
    }
}

impl Variable {
    fn value(&self, program: &Program, entry: &Entry) -> (String, Option<f64>) {
        let bytes = &entry.bytes[..usize::from(entry.length)];
        if bytes.len() != self.size as usize {
            // Only a part was used, and nobody tells which one.
            let value = u32::from_le_bytes(entry.bytes);
            return (format!("{value:#x} in {} of its bytes", bytes.len()), None);
        }
        let text = program.text_of(&self.place, bytes, Format::Automatic, &mut Nothing);
        (text, program.number_in(&self.place, bytes))
    }
}

/// The memory has other values by now.
struct Nothing;

impl Context for Nothing {
    fn memory(&mut self, _: u32, _: &mut [u8]) -> bool {
        false
    }

    fn register(&mut self, _: u16) -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn sample() -> Program {
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../symbols/tests/data/sample-O0.elf");
        Program::load(&file).unwrap().0
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn refuses_what_one_packet_cannot_carry() {
        let program = sample();
        for wrong in ["channels", "second", "missing"] {
            assert!(variables(&program, &names(&[wrong]), Access::Any).is_err());
        }
        assert!(variables(&program, &[], Access::Any).is_err());
        let good = names(&["total", "channels[1].gain", "second.values[1][2]"]);
        let found = variables(&program, &good, Access::Change).unwrap();
        let sizes: Vec<_> = found.iter().map(|one| one.part.size).collect();
        assert_eq!(sizes, [4, 4, 2]);
        assert_eq!(found[0].part.access, probe::Access::Write);
    }

    #[test]
    fn tells_who_wrote_which_value() {
        let program = sample();
        let wanted = names(&["total", "channels[1].gain"]);
        let found = variables(&program, &wanted, Access::Write).unwrap();
        // The other units belong to somebody else.
        let mut log = Log::new(found, &[1, 3]);
        let function = program.symbol("SysTick_Handler").unwrap() & !1;
        log.place(1, function);
        log.access(1, true, 7u32.to_le_bytes(), 4);
        log.access(0, true, [0; 4], 4);
        log.time(500);
        log.access(3, true, 2.5f32.to_le_bytes(), 4);
        // Still on its way from an earlier recording of reads.
        log.access(3, false, [0; 4], 4);
        log.time(1000);
        let report = log.report(&program, 1_000_000, 10);
        let [first, second] = &report.entries[..] else {
            panic!("{:?}", report.entries);
        };
        assert_eq!((first.value.as_str(), first.seconds), ("7", 0.0005));
        assert_eq!(first.function.as_deref(), Some("SysTick_Handler"));
        assert_eq!((second.number, second.function.as_ref()), (Some(2.5), None));
        assert_eq!(report.variables[0].writes, 1);
        assert_eq!(log.report(&program, 1, 1).entries.len(), 1);
    }

    #[test]
    fn a_gap_separates_an_instruction_from_the_next_value() {
        let program = sample();
        let found = variables(&program, &names(&["total"]), Access::Write).unwrap();
        let mut log = Log::new(found, &[0]);
        log.place(0, program.symbol("SysTick_Handler").unwrap());
        log.gap();
        log.access(0, true, [1, 0, 0, 0], 2);
        log.time(1);
        let entry = &log.report(&program, 1, 1).entries[0];
        assert_eq!(entry.function, None);
        assert_eq!(entry.value, "0x1 in 2 of its bytes");
    }
}
