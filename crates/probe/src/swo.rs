//! The SWO pin: one wire that carries text and timing out of a Cortex-M core.
//!
//! The units of the core are the same in all chips. Only the way to the pin
//! differs between the manufacturers.

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::{Access, Error, Probe, Result, Watchpoint, cortex_m::DWT_COMP0, dbgmcu::debug_control};

const DEMCR: u32 = 0xE000_EDFC;
const TRACE_ENABLE: u32 = 1 << 24;

const DWT_CONTROL: u32 = 0xE000_1000;
const DWT_CYCLES: u32 = 1 << 0;
/// Divides the rate of the samples by one more than this.
const DWT_SAMPLE_RELOAD: u32 = 0b1111 << 1;
/// Samples count in steps of 1024 cycles, not 64.
const DWT_SLOW_SAMPLES: u32 = 1 << 9;
/// A synchronisation every 2 to the power of 24 cycles.
const DWT_SYNC: u32 = 1 << 10;
const DWT_SAMPLES: u32 = 1 << 12;
const DWT_EXCEPTIONS: u32 = 1 << 16;
/// The number of units is in the highest bits.
const DWT_UNITS: u32 = 28;
/// Set in the function of a unit of Armv8-M, whose bits mean something else.
const DWT_ARMV8: u32 = 0b11111 << 27;
/// Everything that is set here. The other bits belong to other functions.
const DWT_OURS: u32 = 0x1FFE;

const ITM_PORTS: u32 = 0xE000_0E00;
const ITM_PRIVILEGE: u32 = 0xE000_0E40;
const ITM_CONTROL: u32 = 0xE000_0E80;
const ITM_LOCK: u32 = 0xE000_0FB0;
const ITM_KEY: u32 = 0xC5AC_CE55;
/// On, with time, synchronisation and the packets of the DWT, as source 1.
const ITM_ON: u32 = 1 << 16 | 0b1111;
/// Which part of the clock counts the time: each cycle, or every 4th, 16th or,
/// with all bits set, every 64th.
const ITM_TIME: u32 = 0b11 << 8;

/// It still has something to send.
const ITM_BUSY: u32 = 1 << 23;
/// Longest time to wait for that.
const SENDING: Duration = Duration::from_millis(50);

const TPIU_WIDTH: u32 = 0xE004_0004;
const TPIU_DIVIDER: u32 = 0xE004_0010;
const TPIU_PROTOCOL: u32 = 0xE004_00F0;
const TPIU_FORMATTER: u32 = 0xE004_0304;
/// Like a serial port.
const PROTOCOL_UART: u32 = 2;
/// Without the frames that only a parallel port needs.
const FORMATTER_OFF: u32 = 1 << 8;
const LARGEST_DIVIDER: u32 = 1 << 13;

/// `CLOCK.TRACECONFIG`, with the fastest clock and one pin.
const NORDIC_TRACE: u32 = 0x4000_055C;
const NORDIC_SERIAL: u32 = 1 << 16;
const NORDIC_CLOCK_HZ: u32 = 32_000_000;
const NORDIC_CORE_HZ: u32 = 64_000_000;
/// The unit that watches the memory for a SoftDevice (MWU): which events it
/// tells the core, and what it has seen the program write.
const NORDIC_WATCH_ON: u32 = 0x4002_0304;
const NORDIC_WATCH_OFF: u32 = 0x4002_0308;
const NORDIC_WATCH_EVENTS: [u32; 2] = [0x4002_0160, 0x4002_0168];
const NORDIC_WATCH_SEEN: [u32; 2] = [0x4002_0400, 0x4002_0408];
/// An output with high drive.
const NORDIC_PIN: u32 = 0x301;

/// How the signal of a chip reaches its pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Bits to set in the register `DBGMCU_CR`. The pin is PB3.
    Stm32 { register: u32, bits: u32 },
    /// The configuration of the only possible pin.
    Nordic { pin: u32 },
}

fn way(chip: &str) -> Option<Way> {
    let chip = chip.to_ascii_uppercase();
    let is = |names: &[&str]| names.iter().any(|name| chip.starts_with(name));
    let register = debug_control(&chip).map(|control| control.register);
    let stm32 = |bits| register.map(|register| Way::Stm32 { register, bits });
    if is(&[
        "STM32F1", "STM32F2", "STM32F3", "STM32F4", "STM32F7", "STM32G4", "STM32L1", "STM32L4",
        "STM32WB5",
    ]) {
        stm32(1 << 5)
    } else if is(&["STM32C5", "STM32H5", "STM32L5", "STM32U5"]) {
        stm32(0b11 << 4)
    } else if is(&["NRF52832"]) {
        // P0.18
        Some(Way::Nordic { pin: 0x5000_0748 })
    } else if is(&["NRF52833", "NRF52840"]) {
        // P1.00
        Some(Way::Nordic { pin: 0x5000_0A00 })
    } else {
        None
    }
}

/// Whether the way to the pin is known, and the chip has one.
pub fn supports(chip: &str) -> bool {
    way(chip).is_some()
}

/// The speed of the core, if all chips of this kind have the same.
pub fn fixed_clock(chip: &str) -> Option<u32> {
    matches!(way(chip)?, Way::Nordic { .. }).then_some(NORDIC_CORE_HZ)
}

/// What the chip tells besides text. It needs most of the pin.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tell {
    Text,
    Interrupts,
    /// And samples of the place in the program.
    Timing,
}

/// How the chip sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sending {
    pub bits_per_second: u32,
    /// Cycles of the core for each unit of its time.
    pub unit: u32,
}

/// Makes the chip send and the probe receive.
pub fn start(probe: &mut dyn Probe, chip: &str, core_hz: u32, tell: Tell) -> Result<Sending> {
    let way = way(chip).ok_or_else(|| {
        Error::Unsupported(format!(
            "the SWO pin of {chip} is not known here. STM32C5, F1 to F4, F7, G4, H5, L1, L4, L5, U5 \
             and WB, nRF52832, nRF52833 and nRF52840 can be used"
        ))
    })?;
    let source = match way {
        Way::Stm32 { .. } => core_hz,
        Way::Nordic { .. } => NORDIC_CLOCK_HZ,
    };
    let divider = probe.start_trace(source)?;
    let result = send(probe, way, divider, core_hz, tell);
    if result.is_err() {
        probe.stop_trace().ok();
    }
    result.map(|unit| Sending {
        bits_per_second: source / divider,
        unit,
    })
}

/// Returns the cycles of the core for each unit of its time.
fn send(probe: &mut dyn Probe, way: Way, divider: u32, core_hz: u32, tell: Tell) -> Result<u32> {
    set(probe, DEMCR, TRACE_ENABLE, TRACE_ENABLE)?;
    match way {
        Way::Stm32 { register, bits } => set(probe, register, bits, bits)?,
        Way::Nordic { pin } => {
            unwatched(probe, |probe| write(probe, NORDIC_TRACE, NORDIC_SERIAL))?;
            write(probe, pin, NORDIC_PIN)?;
        }
    }
    // Quiet while the speed changes. The program can have switched it on.
    write(probe, ITM_LOCK, ITM_KEY)?;
    become_quiet(probe)?;
    write(probe, TPIU_WIDTH, 1)?;
    write(probe, TPIU_PROTOCOL, PROTOCOL_UART)?;
    write(probe, TPIU_DIVIDER, divider - 1)?;
    write(probe, TPIU_FORMATTER, FORMATTER_OFF)?;
    let mut dwt = DWT_CYCLES | DWT_SLOW_SAMPLES | DWT_SYNC | samples_reload(core_hz) << 1;
    if tell != Tell::Text {
        dwt |= DWT_EXCEPTIONS;
    }
    if tell == Tell::Timing {
        dwt |= DWT_SAMPLES;
    }
    // The chip keeps only about ten bytes until the pin has sent them. Each
    // interrupt tells three things, and the time of each takes room too, unless
    // it is the same as before. In units of 64 cycles it mostly is, and two
    // interrupts at the same moment fit. With 16 cycles, an STM32F401 still lost
    // one of them at a third of the distances, with 1 at nearly all.
    let time = match tell {
        Tell::Interrupts => ITM_TIME,
        _ => 0,
    };
    write(probe, ITM_PRIVILEGE, 0)?;
    write(probe, ITM_CONTROL, ITM_ON | time)?;
    // Not every core can: a Cortex-M7 leaves the bits empty, and counts each cycle.
    let accepted = (probe.read_u32(ITM_CONTROL)? & ITM_TIME) >> ITM_TIME.trailing_zeros();
    write(probe, ITM_PORTS, u32::MAX)?;
    // What makes events comes last. Nobody would send them before, and each
    // record would begin with a gap.
    set(probe, DWT_CONTROL, DWT_OURS | DWT_EXCEPTIONS, dwt)?;
    // 1, 4, 16 or 64.
    Ok(1 << (2 * accepted))
}

/// A SoftDevice owns the clocks and stops the program if something else writes
/// to them. It cannot tell the debugger from the program.
fn unwatched(
    probe: &mut dyn Probe,
    action: impl FnOnce(&mut dyn Probe) -> Result<()>,
) -> Result<()> {
    let watched = probe.read_u32(NORDIC_WATCH_ON)?;
    if watched == 0 {
        return action(probe);
    }
    write(probe, NORDIC_WATCH_OFF, watched)?;
    let result = action(probe);
    for seen in NORDIC_WATCH_SEEN {
        write(probe, seen, u32::MAX)?;
    }
    for event in NORDIC_WATCH_EVENTS {
        write(probe, event, 0)?;
    }
    write(probe, NORDIC_WATCH_ON, watched)?;
    result
}

/// About 5000 samples per second, or as slow as the core can. With
/// more, a pin of 2 Mbit/s loses interrupts.
fn samples_reload(core_hz: u32) -> u32 {
    const WANTED: u32 = 5_000;
    (core_hz / 1024 / WANTED)
        .saturating_sub(1)
        .min(DWT_SAMPLE_RELOAD >> 1)
}

/// Tells each access to these places, and with `places` also the instruction
/// that writes. Returns the unit of the chip for each of them.
pub fn record(probe: &mut dyn Probe, wanted: &[Watchpoint], places: bool) -> Result<Vec<usize>> {
    if probe.read_u32(DWT_COMP0 + 8)? & DWT_ARMV8 != 0 {
        return Err(Error::Unsupported(
            "accesses can be recorded on Cortex-M3, M4 and M7 so far, not on newer cores".into(),
        ));
    }
    stop_record(probe)?;
    let mut free = Vec::new();
    for unit in units(probe)? {
        if probe.read_u32(unit_address(unit) + 8)? & 0b1111 == 0 {
            free.push(unit);
        }
    }
    if free.len() < wanted.len() {
        return Err(Error::Target(format!(
            "this chip can observe {} more places now, not {}. Record fewer variables, or remove \
             what stops at a variable",
            free.len(),
            wanted.len()
        )));
    }
    free.truncate(wanted.len());
    for (unit, place) in free.iter().zip(wanted) {
        let unit = unit_address(*unit);
        write(probe, unit, place.address)?;
        write(probe, unit + 4, place.size.trailing_zeros())?;
        write(probe, unit + 8, record_function(place.access, places))?;
    }
    Ok(free)
}

/// Writing tells the instruction and the value, the others only the value. With
/// the instruction too, an STM32F446 lost about every second access of a program
/// that used its variable again after a few cycles.
fn record_function(access: Access, places: bool) -> u32 {
    match access {
        Access::Any => 0b0010,
        Access::Read => 0b1100,
        Access::Write if places => 0b1111,
        Access::Write => 0b1101,
    }
}

fn units(probe: &mut dyn Probe) -> Result<std::ops::Range<usize>> {
    Ok(0..(probe.read_u32(DWT_CONTROL)? >> DWT_UNITS) as usize)
}

fn unit_address(unit: usize) -> u32 {
    DWT_COMP0 + 16 * unit as u32
}

fn stop_record(probe: &mut dyn Probe) -> Result<()> {
    for unit in units(probe)? {
        let function = unit_address(unit) + 8;
        let value = probe.read_u32(function)?;
        // Only these record, the others stop the program.
        let records = matches!(value & 0b1111, 0b0001..=0b0011 | 0b1100..=0b1111);
        if value & DWT_ARMV8 == 0 && records {
            write(probe, function, 0)?;
        }
    }
    Ok(())
}

/// Ends it. The pin belongs to the program again after the next reset.
pub fn stop(probe: &mut dyn Probe) -> Result<()> {
    let quiet = become_quiet(probe);
    probe.stop_trace()?;
    quiet
}

/// First what makes events, then the unit that sends them. What is left in it
/// would come out at the start of the next record, as part of that one.
fn become_quiet(probe: &mut dyn Probe) -> Result<()> {
    let quiet = write(probe, ITM_PORTS, 0)
        .and_then(|()| set(probe, DWT_CONTROL, DWT_SAMPLES | DWT_EXCEPTIONS, 0))
        .and_then(|()| stop_record(probe))
        .and_then(|()| wait_until_sent(probe));
    quiet.and(write(probe, ITM_CONTROL, 0))
}

/// Gives up after a while, because a pin without a clock never sends.
fn wait_until_sent(probe: &mut dyn Probe) -> Result<()> {
    let end = Instant::now() + SENDING;
    while probe.read_u32(ITM_CONTROL)? & ITM_BUSY != 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Ends what a debugger has left on that could not end in order. A program that
/// writes to the trace would wait forever, and no reset helps. What the program
/// has switched on by itself stays.
pub fn stop_left_over(probe: &mut dyn Probe) -> Result<()> {
    if probe.read_u32(ITM_CONTROL)? & !(ITM_BUSY | ITM_TIME) == ITM_ON {
        stop(probe)?;
    }
    Ok(())
}

fn write(probe: &mut dyn Probe, address: u32, value: u32) -> Result<()> {
    probe.write_memory(address, &value.to_le_bytes())
}

/// Changes only the bits of `mask`.
fn set(probe: &mut dyn Probe, address: u32, mask: u32, value: u32) -> Result<()> {
    let old = probe.read_u32(address)?;
    write(probe, address, old & !mask | value)
}

/// The smallest divider of a clock for a speed that the probe can receive, and
/// that speed.
pub fn divider(source_hz: u32, fastest: u32, can: impl Fn(u32) -> bool) -> Option<(u32, u32)> {
    let first = source_hz.div_ceil(fastest.max(1)).max(1);
    (first..=LARGEST_DIVIDER)
        .map(|divider| (divider, source_hz / divider))
        .take_while(|(_, speed)| *speed >= 9600)
        .find(|(_, speed)| can(*speed))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn chooses_a_speed_that_both_sides_have() {
        assert_eq!(
            divider(168_000_000, 2_000_000, |_| true),
            Some((84, 2_000_000))
        );
        assert_eq!(
            divider(32_000_000, 4_000_000, |_| true),
            Some((8, 4_000_000))
        );
        let even = |speed: u32| 6_000_000 % speed == 0;
        assert_eq!(divider(72_000_000, 4_000_000, even), Some((24, 3_000_000)));
        assert_eq!(divider(4_000, 2_000_000, |_| true), None);
    }

    #[test]
    fn knows_the_way_to_the_pin() {
        assert!(matches!(way("STM32F407VG"), Some(Way::Stm32 { .. })));
        assert_eq!(way("nRF52840_xxAA"), Some(Way::Nordic { pin: 0x5000_0A00 }));
        assert_eq!(way("STM32F030R8"), None);
        assert_eq!(fixed_clock("nRF52832_xxAA"), Some(64_000_000));
        assert_eq!(fixed_clock("STM32F407VG"), None);
    }

    #[test]
    fn every_way_to_record_is_told_apart_from_a_halt() {
        for access in [Access::Any, Access::Read, Access::Write] {
            // These would stop the program.
            for places in [false, true] {
                assert!(!(0b0100..=0b0111).contains(&record_function(access, places)));
            }
        }
    }

    #[test]
    fn takes_about_five_thousand_samples() {
        assert_eq!(samples_reload(168_000_000), 15);
        assert_eq!(samples_reload(64_000_000), 11);
        assert_eq!(samples_reload(8_000_000), 0);
    }

    #[test]
    fn a_softdevice_does_not_see_the_debugger_write() {
        let mut chip = Chip::default();
        let mut start = |watched| {
            chip.memory.insert(NORDIC_WATCH_ON, watched);
            chip.written.clear();
            unwatched(&mut chip, |probe| write(probe, NORDIC_TRACE, NORDIC_SERIAL)).unwrap();
            chip.written.clone()
        };
        assert_eq!(start(0), [NORDIC_TRACE]);
        let all = start(0x0100_0001);
        assert_eq!(all[..2], [NORDIC_WATCH_OFF, NORDIC_TRACE]);
        // What it has seen is gone before it tells the core again.
        assert_eq!(all.last(), Some(&NORDIC_WATCH_ON));
        assert_eq!(chip.memory[&NORDIC_WATCH_ON], 0x0100_0001);
        assert!(NORDIC_WATCH_EVENTS.iter().all(|event| all.contains(event)));
    }

    /// A chip whose trace unit sends for a while after its last event.
    #[derive(Default)]
    struct Chip {
        memory: HashMap<u32, u32>,
        /// How often it still answers that it sends.
        left: u32,
        lost: bool,
        written: Vec<u32>,
        /// Bits of the ITM that it does not have.
        missing: u32,
    }

    impl Chip {
        fn that_sends() -> Self {
            let memory = [
                (DWT_CONTROL, 4 << DWT_UNITS),
                (ITM_CONTROL, ITM_ON),
                (DWT_COMP0 + 8, 0b1101),
            ];
            Self {
                memory: memory.into(),
                left: 3,
                ..Self::default()
            }
        }
    }

    impl Probe for Chip {
        fn read_memory(&mut self, address: u32, data: &mut [u8]) -> Result<()> {
            let mut value = self.memory.get(&address).copied().unwrap_or(0);
            if address == ITM_CONTROL && self.left > 0 {
                value |= ITM_BUSY;
                self.left -= 1;
            }
            data.copy_from_slice(&value.to_le_bytes()[..data.len()]);
            Ok(())
        }

        fn write_memory(&mut self, address: u32, data: &[u8]) -> Result<()> {
            let value = u32::from_le_bytes(data.try_into().unwrap());
            self.written.push(address);
            if address == ITM_CONTROL && value == 0 {
                let records = self.memory[&(DWT_COMP0 + 8)] != 0;
                self.lost = records || self.left > 0;
            }
            let missing = if address == ITM_CONTROL {
                self.missing
            } else {
                0
            };
            self.memory.insert(address, value & !missing);
            Ok(())
        }

        fn stop_trace(&mut self) -> Result<()> {
            Ok(())
        }

        fn version(&self) -> String {
            unimplemented!()
        }
        fn target_voltage_mv(&mut self) -> Result<Option<u32>> {
            unimplemented!()
        }
        fn halted(&mut self) -> Result<Option<crate::Halt>> {
            unimplemented!()
        }
        fn halt(&mut self) -> Result<()> {
            unimplemented!()
        }
        fn run(&mut self) -> Result<()> {
            unimplemented!()
        }
        fn step(&mut self) -> Result<()> {
            unimplemented!()
        }
        fn reset_and_halt(&mut self) -> Result<()> {
            unimplemented!()
        }
        fn read_register(&mut self, _: crate::Register) -> Result<u32> {
            unimplemented!()
        }
        fn write_register(&mut self, _: crate::Register, _: u32) -> Result<()> {
            unimplemented!()
        }
        fn breakpoint_limit(&mut self) -> Result<usize> {
            unimplemented!()
        }
        fn set_breakpoint(&mut self, _: u32) -> Result<()> {
            unimplemented!()
        }
        fn clear_breakpoint(&mut self, _: u32) -> Result<()> {
            unimplemented!()
        }
        fn watchpoint_limits(&mut self) -> Result<crate::WatchpointLimits> {
            unimplemented!()
        }
        fn set_watchpoint(&mut self, _: &Watchpoint) -> Result<()> {
            unimplemented!()
        }
        fn clear_watchpoint(&mut self, _: &Watchpoint) -> Result<()> {
            unimplemented!()
        }
        fn watchpoint_hit(&mut self) -> Result<Option<u32>> {
            unimplemented!()
        }
        fn program(&mut self, _: &std::path::Path) -> Result<()> {
            unimplemented!()
        }
    }

    /// Otherwise it comes out at the start of the next record.
    #[test]
    fn sends_everything_before_it_stops() {
        let mut chip = Chip::that_sends();
        stop(&mut chip).unwrap();
        assert_eq!(chip.memory[&ITM_CONTROL], 0);
        assert!(!chip.lost);
    }

    #[test]
    fn sends_everything_before_the_speed_changes() {
        let mut chip = Chip::that_sends();
        let way = way("STM32F407VG").unwrap();
        send(&mut chip, way, 84, 168_000_000, Tell::Timing).unwrap();
        assert!(!chip.lost);
        let place = |address| chip.written.iter().position(|one| *one == address);
        assert!(place(ITM_CONTROL) < place(TPIU_DIVIDER));
        assert_eq!(chip.memory[&ITM_CONTROL], ITM_ON);
    }

    #[test]
    fn a_record_of_interrupts_has_room_for_all_of_them() {
        let mut chip = Chip::that_sends();
        let way = way("STM32F407VG").unwrap();
        let unit = send(&mut chip, way, 84, 168_000_000, Tell::Interrupts).unwrap();
        assert_eq!((chip.memory[&ITM_CONTROL], unit), (ITM_ON | ITM_TIME, 64));
        // Events only when something sends them.
        assert_eq!(chip.written.last(), Some(&DWT_CONTROL));
        // Another start finds it, if this one could not end in order.
        chip.left = 0;
        stop_left_over(&mut chip).unwrap();
        assert_eq!(chip.memory[&ITM_CONTROL], 0);
        // The time for places in the program is as exact as it can be.
        let unit = send(&mut chip, way, 84, 168_000_000, Tell::Timing).unwrap();
        assert_eq!(unit, 1);
    }

    #[test]
    fn the_chip_tells_which_unit_of_time_it_has() {
        let mut chip = Chip::that_sends();
        chip.missing = ITM_TIME;
        let way = way("STM32F746NG").unwrap();
        let unit = send(&mut chip, way, 42, 84_000_000, Tell::Interrupts).unwrap();
        assert_eq!(unit, 1);
    }
}
