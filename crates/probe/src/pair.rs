//! Two cores of one chip that run the same program, such as those of an RP2040.
//! Each has a connection of its own, and together they look like one probe that
//! shows one of them.
//!
//! They stop and run together. SEGGER asks for one instance of the debugger for
//! each core (UM08001, 2.8), and offers no trigger between them. So the second
//! one stops a few milliseconds after the first.

use std::{collections::BTreeSet, path::Path};

use crate::{Architecture, Error, Halt, Probe, Register, Result, Watchpoint, WatchpointLimits};

/// Connects to the second core.
pub type Open = Box<dyn FnMut() -> Result<Box<dyn Probe>> + Send>;

/// The name of the core that runs the same program as `chip`, if it has one.
pub fn second_core(chip: &str) -> Option<String> {
    let first = chip.strip_suffix("_0")?;
    let is_arm = first.starts_with("RP2") && first.contains("_M");
    is_arm.then(|| format!("{first}_1"))
}

pub struct Pair {
    /// The first one starts the chip. The second is missing while the program
    /// is written.
    cores: Vec<Box<dyn Probe>>,
    /// The one that is shown.
    shown: usize,
    /// Why a core stopped by itself while another one was shown. Nobody has
    /// seen it yet.
    unseen: [Option<Halt>; 2],
    /// Whether they ran since the last look. A core that stays halted still
    /// tells its old reason, also the one of a reset.
    ran: bool,
    /// For a new connection to the second core.
    breakpoints: BTreeSet<u32>,
    watchpoints: Vec<Watchpoint>,
    open: Open,
}

impl Pair {
    /// `open` connects to the second core again after writing.
    pub fn new(first: Box<dyn Probe>, second: Box<dyn Probe>, open: Open) -> Self {
        Self {
            cores: vec![first, second],
            shown: 0,
            unseen: [None; 2],
            ran: true,
            breakpoints: BTreeSet::new(),
            watchpoints: Vec::new(),
            open,
        }
    }

    fn shown(&mut self) -> &mut dyn Probe {
        self.cores[self.shown].as_mut()
    }

    fn all<T>(&mut self, mut act: impl FnMut(&mut dyn Probe) -> Result<T>) -> Result<()> {
        self.keep_second()?;
        for core in &mut self.cores {
            act(core.as_mut())?;
        }
        Ok(())
    }

    /// Connects again if the program has reset the second core. That also takes
    /// away its breakpoints.
    fn keep_second(&mut self) -> Result<()> {
        if self.cores.len() > 1 {
            match self.cores[1].halted() {
                Err(Error::OtherCore) => self.cores.truncate(1),
                Err(error) => return Err(error),
                Ok(_) => return Ok(()),
            }
        }
        let mut second = (self.open)()?;
        for address in &self.breakpoints {
            second.set_breakpoint(*address)?;
        }
        for watchpoint in &self.watchpoints {
            second.set_watchpoint(watchpoint)?;
        }
        self.cores.push(second);
        Ok(())
    }

    /// Halts those that still run, and remembers which had stopped already.
    fn halt_others(&mut self) -> Result<()> {
        if !std::mem::take(&mut self.ran) {
            return Ok(());
        }
        self.keep_second()?;
        for index in 0..self.cores.len() {
            if index == self.shown {
                continue;
            }
            let core = &mut self.cores[index];
            if core.halted()?.is_none() {
                core.halt()?;
            }
            // Asked again, because it can have stopped by itself meanwhile.
            let reason = core.halted()?.filter(|reason| *reason != Halt::Request);
            self.unseen[index] = self.unseen[index].or(reason);
        }
        Ok(())
    }

    /// The library writes only through the first core, and its reset leaves the
    /// second one where it was.
    fn alone(&mut self, act: impl FnOnce(&mut dyn Probe) -> Result<()>) -> Result<()> {
        self.cores.truncate(1);
        self.shown = 0;
        self.unseen = [None; 2];
        act(self.cores[0].as_mut())?;
        self.keep_second()?;
        self.ran = false;
        self.cores[1].reset_and_halt()
    }
}

impl Probe for Pair {
    fn version(&self) -> String {
        self.cores[0].version()
    }

    fn relies_on(&self) -> Option<(&'static str, String)> {
        self.cores[0].relies_on()
    }

    fn is_connected(&self) -> bool {
        self.cores.iter().all(|core| core.is_connected())
    }

    fn architecture(&self) -> Architecture {
        self.cores[0].architecture()
    }

    fn chip(&self) -> Option<&'static str> {
        self.cores[0].chip()
    }

    fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
        self.cores[0].target_voltage_mv()
    }

    fn cores(&self) -> usize {
        2
    }

    fn shown_core(&self) -> usize {
        self.shown
    }

    fn show_core(&mut self, index: usize) -> Result<()> {
        if index >= self.cores() {
            return Err(Error::Unsupported(format!("there is no core {index}")));
        }
        self.shown = index;
        Ok(())
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
        self.shown().read_memory(address, data)
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
        self.shown().write_memory(address, data)
    }

    fn halted(&mut self) -> Result<Option<Halt>> {
        let shown = self.shown;
        if let Some(reason) = self.unseen[shown].take() {
            return Ok(Some(reason));
        }
        self.keep_second()?;
        // The one that is shown comes first, if both have stopped.
        let mut order: Vec<usize> = (0..self.cores.len()).collect();
        order.swap(0, shown);
        for index in order {
            if let Some(reason) = self.cores[index].halted()? {
                self.shown = index;
                self.halt_others()?;
                return Ok(Some(reason));
            }
        }
        Ok(None)
    }

    fn halt(&mut self) -> Result<()> {
        self.shown().halt()?;
        self.halt_others()
    }

    fn run(&mut self) -> Result<()> {
        self.unseen[self.shown] = None;
        // The other one stands at a breakpoint that nobody has seen. Running on
        // would lose it.
        if let Some(index) = self.unseen.iter().position(Option::is_some) {
            self.shown = index;
            return Ok(());
        }
        self.ran = true;
        // The first one last: its program can reset the second one at once, and
        // that one would then start from what the probe knew before.
        for core in self.cores.iter_mut().rev() {
            core.run()?;
        }
        Ok(())
    }

    fn step(&mut self) -> Result<()> {
        self.shown().step()
    }

    fn reset_and_halt(&mut self) -> Result<()> {
        self.shown = 0;
        self.unseen = [None; 2];
        self.ran = false;
        self.all(|core| core.reset_and_halt())
    }

    fn read_register(&mut self, register: Register) -> Result<u32> {
        self.shown().read_register(register)
    }

    fn write_register(&mut self, register: Register, value: u32) -> Result<()> {
        self.shown().write_register(register, value)
    }

    fn catches_faults(&self) -> bool {
        self.cores[0].catches_faults()
    }

    fn breakpoint_limit(&mut self) -> Result<usize> {
        self.cores[0].breakpoint_limit()
    }

    fn set_breakpoint(&mut self, address: u32) -> Result<()> {
        self.all(|core| core.set_breakpoint(address))?;
        self.breakpoints.insert(address);
        Ok(())
    }

    fn set_breakpoint_here(&mut self, address: u32) -> Result<()> {
        self.shown().set_breakpoint(address)
    }

    fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
        self.breakpoints.remove(&address);
        self.all(|core| core.clear_breakpoint(address))
    }

    fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
        self.cores[0].watchpoint_limits()
    }

    fn set_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.all(|core| core.set_watchpoint(watchpoint))?;
        self.watchpoints.push(*watchpoint);
        Ok(())
    }

    fn clear_watchpoint(&mut self, watchpoint: &Watchpoint) -> Result<()> {
        self.watchpoints.retain(|one| one != watchpoint);
        self.all(|core| core.clear_watchpoint(watchpoint))
    }

    fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
        self.shown().watchpoint_hit()
    }

    fn program(&mut self, elf: &Path) -> Result<()> {
        self.alone(|first| first.program(elf))
    }

    fn erase(&mut self) -> Result<()> {
        self.alone(|first| first.erase())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Default)]
    struct State {
        halted: Option<Halt>,
        steps: u32,
        resets: u32,
        breakpoints: Vec<u32>,
        /// The program has reset it.
        lost: bool,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<State>>);

    impl Fake {
        fn stop(&self, reason: Halt) {
            self.0.lock().unwrap().halted = Some(reason);
        }

        fn is_halted(&self) -> bool {
            self.0.lock().unwrap().halted.is_some()
        }
    }

    impl Probe for Fake {
        fn version(&self) -> String {
            String::new()
        }

        fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
            Ok(None)
        }

        fn read_memory(&mut self, _: u32, _: &mut [u8]) -> Result<()> {
            Ok(())
        }

        fn write_memory(&mut self, _: u32, _: &[u8]) -> Result<()> {
            Ok(())
        }

        fn halted(&mut self) -> Result<Option<Halt>> {
            let state = self.0.lock().unwrap();
            if state.lost {
                return Err(Error::OtherCore);
            }
            Ok(state.halted)
        }

        fn halt(&mut self) -> Result<()> {
            self.0.lock().unwrap().halted.get_or_insert(Halt::Request);
            Ok(())
        }

        fn run(&mut self) -> Result<()> {
            self.0.lock().unwrap().halted = None;
            Ok(())
        }

        fn step(&mut self) -> Result<()> {
            self.0.lock().unwrap().steps += 1;
            Ok(())
        }

        fn reset_and_halt(&mut self) -> Result<()> {
            self.0.lock().unwrap().resets += 1;
            // The core stops there by catching its reset vector.
            self.stop(Halt::Fault);
            Ok(())
        }

        fn read_register(&mut self, _: Register) -> Result<u32> {
            Ok(0)
        }

        fn write_register(&mut self, _: Register, _: u32) -> Result<()> {
            Ok(())
        }

        fn breakpoint_limit(&mut self) -> Result<usize> {
            Ok(4)
        }

        fn set_breakpoint(&mut self, address: u32) -> Result<()> {
            self.0.lock().unwrap().breakpoints.push(address);
            Ok(())
        }

        fn clear_breakpoint(&mut self, address: u32) -> Result<()> {
            let mut state = self.0.lock().unwrap();
            state.breakpoints.retain(|one| *one != address);
            Ok(())
        }

        fn watchpoint_limits(&mut self) -> Result<WatchpointLimits> {
            Ok(WatchpointLimits { count: 2, size: 4 })
        }

        fn set_watchpoint(&mut self, _: &Watchpoint) -> Result<()> {
            Ok(())
        }

        fn clear_watchpoint(&mut self, _: &Watchpoint) -> Result<()> {
            Ok(())
        }

        fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
            Ok(None)
        }

        fn program(&mut self, _: &Path) -> Result<()> {
            self.stop(Halt::Request);
            Ok(())
        }
    }

    fn pair() -> (Pair, Fake, Fake) {
        let (first, second) = (Fake::default(), Fake::default());
        let other = second.clone();
        let open = Box::new(move || {
            other.0.lock().unwrap().lost = false;
            Ok(Box::new(other.clone()) as Box<dyn Probe>)
        });
        let pair = Pair::new(Box::new(first.clone()), Box::new(second.clone()), open);
        (pair, first, second)
    }

    #[test]
    fn knows_the_chips_with_two_equal_cores() {
        assert_eq!(second_core("RP2040_M0_0").unwrap(), "RP2040_M0_1");
        assert_eq!(second_core("RP2350A_M33_0").unwrap(), "RP2350A_M33_1");
        for chip in [
            "RP2040_M0_1",
            "RP2350A_RV32_0",
            "STM32F401RE",
            "nRF5340_xxAA_APP",
        ] {
            assert_eq!(second_core(chip), None, "{chip}");
        }
    }

    #[test]
    fn a_core_that_stops_is_shown_and_stops_the_other() {
        let (mut pair, first, second) = pair();
        assert_eq!(pair.halted().unwrap(), None);
        second.stop(Halt::Breakpoint);
        assert_eq!(pair.halted().unwrap(), Some(Halt::Breakpoint));
        assert_eq!(pair.shown_core(), 1);
        assert!(first.is_halted());
        pair.run().unwrap();
        assert!(!first.is_halted() && !second.is_halted());
    }

    #[test]
    fn two_breakpoints_at_once_are_both_seen() {
        let (mut pair, first, second) = pair();
        first.stop(Halt::Breakpoint);
        second.stop(Halt::Breakpoint);
        assert_eq!(pair.halted().unwrap(), Some(Halt::Breakpoint));
        assert_eq!(pair.shown_core(), 0);
        pair.run().unwrap();
        assert_eq!(pair.halted().unwrap(), Some(Halt::Breakpoint));
        assert_eq!(pair.shown_core(), 1);
        assert!(first.is_halted(), "nothing ran in between");
        pair.run().unwrap();
        assert_eq!(pair.halted().unwrap(), None);
    }

    #[test]
    fn only_the_shown_core_steps_and_gets_a_breakpoint_of_a_step() {
        let (mut pair, first, second) = pair();
        pair.halt().unwrap();
        pair.show_core(1).unwrap();
        pair.step().unwrap();
        pair.set_breakpoint(8).unwrap();
        pair.set_breakpoint_here(16).unwrap();
        let (first, second) = (first.0.lock().unwrap(), second.0.lock().unwrap());
        assert_eq!((first.steps, second.steps), (0, 1));
        assert_eq!(first.breakpoints, [8]);
        assert_eq!(second.breakpoints, [8, 16]);
    }

    #[test]
    fn a_breakpoint_that_was_seen_does_not_come_back_after_a_step() {
        let (mut pair, first, second) = pair();
        first.stop(Halt::Breakpoint);
        pair.halted().unwrap();
        pair.show_core(1).unwrap();
        pair.step().unwrap();
        pair.halted().unwrap();
        pair.run().unwrap();
        assert!(!first.is_halted() && !second.is_halted());
    }

    #[test]
    fn a_second_core_that_the_program_resets_gets_its_breakpoints_again() {
        let (mut pair, first, second) = pair();
        pair.set_breakpoint(8).unwrap();
        *second.0.lock().unwrap() = State {
            lost: true,
            ..State::default()
        };
        assert_eq!(pair.halted().unwrap(), None);
        assert_eq!(second.0.lock().unwrap().breakpoints, [8]);
        assert_eq!(first.0.lock().unwrap().breakpoints, [8]);
        second.stop(Halt::Breakpoint);
        pair.halted().unwrap();
        assert_eq!(pair.shown_core(), 1);
    }

    #[test]
    fn a_new_start_begins_with_the_first_core() {
        let (mut pair, first, second) = pair();
        second.stop(Halt::Fault);
        pair.halted().unwrap();
        pair.reset_and_halt().unwrap();
        assert_eq!(pair.shown_core(), 0);
        pair.program(Path::new("a.elf")).unwrap();
        assert_eq!(pair.cores(), 2);
        assert_eq!(first.0.lock().unwrap().resets, 1);
        assert_eq!(second.0.lock().unwrap().resets, 2);
        pair.halted().unwrap();
        pair.run().unwrap();
        assert_eq!(pair.halted().unwrap(), None);
        assert!(pair.show_core(2).is_err());
    }
}
