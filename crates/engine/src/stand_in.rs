//! An STM32 for the tests of what a program in Stop does to the debugger.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use probe::{Halt, Probe, Register, Watchpoint, WatchpointLimits, dbgmcu::debug_control};

use crate::core::{Core, is_core};

pub(crate) const RAM: u32 = 0x2000_0000;
const DHCSR: u32 = 0xE000_EDF0;
const SCR: u32 = 0xE000_ED10;
const CLOCKS: u32 = 0x4002_1018;
const SMALL_DBGMCU: u32 = 0x4001_5804;

/// An STM32 as it was measured: in Stop its memory answers, but not with what is
/// in it.
#[derive(Default)]
pub(crate) struct Chip {
    pub words: HashMap<u32, u32>,
    pub halted: bool,
    pub in_stop: bool,
    /// What it answers then. An STM32F401 has zero, and an STM32F446 the last
    /// word that somebody read.
    pub made_up: u32,
    /// Goes into Stop after this place was used so many times.
    pub stops_after: Option<(u32, u32)>,
    /// Whether it does so just before a write arrives.
    pub loses_write: bool,
    pub halts: u32,
    /// How often somebody asked the core whether it sleeps.
    pub questions: u32,
    pub at_end: Option<(u32, u32)>,
}

#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<Chip>>);

impl Chip {
    fn word(&self, address: u32) -> u32 {
        match address {
            DHCSR => u32::from(self.halted) << 17 | u32::from(self.in_stop) << 18,
            SCR => u32::from(self.in_stop) << 2,
            _ if self.in_stop && !self.halted && !is_core(address) => self.made_up,
            _ => self.words.get(&address).copied().unwrap_or(0),
        }
    }

    fn was_used(&mut self, address: u32) {
        if let Some((place, left)) = &mut self.stops_after
            && *place == address
        {
            *left -= 1;
            self.in_stop = *left == 0;
        }
    }
}

impl Shared {
    pub fn chip(&self) -> std::sync::MutexGuard<'_, Chip> {
        self.0.lock().unwrap()
    }

    pub fn connect(&self, name: &str) -> Core {
        Core::new(Box::new(self.clone()), None, debug_control(name))
    }
}

impl Probe for Shared {
    fn version(&self) -> String {
        String::new()
    }

    fn target_voltage_mv(&mut self) -> probe::Result<Option<u32>> {
        Ok(None)
    }

    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> probe::Result<()> {
        let mut chip = self.chip();
        for (at, part) in (address..).step_by(4).zip(data.chunks_mut(4)) {
            part.copy_from_slice(&chip.word(at).to_le_bytes()[..part.len()]);
        }
        chip.questions += u32::from(address == DHCSR);
        chip.was_used(address);
        Ok(())
    }

    fn write_memory(&mut self, address: u32, data: &[u8]) -> probe::Result<()> {
        let mut chip = self.chip();
        if chip.loses_write {
            chip.was_used(address);
        }
        // Without its clock, the register of a small chip takes nothing.
        let is_off = address == SMALL_DBGMCU && !chip.words.contains_key(&CLOCKS);
        if !is_off && (chip.halted || !chip.in_stop || is_core(address)) {
            let word = u32::from_le_bytes(data.try_into().unwrap());
            chip.words.insert(address, word);
        }
        if !chip.loses_write {
            chip.was_used(address);
        }
        Ok(())
    }

    fn clear_at_end(&mut self, address: u32, bits: u32) -> probe::Result<()> {
        self.chip().at_end = Some((address, bits));
        Ok(())
    }

    fn halted(&mut self) -> probe::Result<Option<Halt>> {
        Ok(self.chip().halted.then_some(Halt::Request))
    }

    fn halt(&mut self) -> probe::Result<()> {
        let mut chip = self.chip();
        chip.halted = true;
        chip.halts += 1;
        Ok(())
    }

    fn run(&mut self) -> probe::Result<()> {
        self.chip().halted = false;
        Ok(())
    }

    fn step(&mut self) -> probe::Result<()> {
        unreachable!()
    }

    fn reset_and_halt(&mut self) -> probe::Result<()> {
        unreachable!()
    }

    fn read_register(&mut self, _: Register) -> probe::Result<u32> {
        unreachable!()
    }

    fn write_register(&mut self, _: Register, _: u32) -> probe::Result<()> {
        unreachable!()
    }

    fn breakpoint_limit(&mut self) -> probe::Result<usize> {
        unreachable!()
    }

    fn set_breakpoint(&mut self, _: u32) -> probe::Result<()> {
        unreachable!()
    }

    fn clear_breakpoint(&mut self, _: u32) -> probe::Result<()> {
        unreachable!()
    }

    fn watchpoint_limits(&mut self) -> probe::Result<WatchpointLimits> {
        unreachable!()
    }

    fn set_watchpoint(&mut self, _: &Watchpoint) -> probe::Result<()> {
        unreachable!()
    }

    fn clear_watchpoint(&mut self, _: &Watchpoint) -> probe::Result<()> {
        unreachable!()
    }

    fn watchpoint_hit(&mut self) -> probe::Result<Option<u32>> {
        unreachable!()
    }

    fn program(&mut self, _: &std::path::Path) -> probe::Result<()> {
        unreachable!()
    }
}
