//! Runs the demo program on the emulated chip. Skipped without QEMU or
//! without a build of the demo.

use std::{path::PathBuf, thread, time::Duration};

use probe::{Halt, Probe, Register};
use probe_emulator::Emulator;

fn demo() -> Option<(Emulator, PathBuf)> {
    let elf = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../firmware/demo/build/motor-control.elf");
    if tools::find(tools::Tool::Emulator, None).is_none() || !elf.is_file() {
        eprintln!("skipped: QEMU or the demo program is missing");
        return None;
    }
    let mut emulator = Emulator::open("STM32F407VG").unwrap();
    emulator.program(&elf).unwrap();
    Some((emulator, elf))
}

#[test]
fn controls_a_real_program() {
    let Some((mut chip, _)) = demo() else { return };
    let reset = chip.read_u32(0x0800_0004).unwrap() & !1;
    assert_eq!(chip.read_register(Register::PC), Ok(reset));
    assert_eq!(chip.halted(), Ok(Some(Halt::Request)));

    chip.step().unwrap();
    let after = chip.read_register(Register::PC).unwrap();
    assert!((1..=4).contains(&(after - reset)), "{after:#x}");

    // The second instruction runs again after a reset.
    chip.reset_and_halt().unwrap();
    chip.set_breakpoint(after).unwrap();
    chip.run().unwrap();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(chip.halted(), Ok(Some(Halt::Breakpoint)));
    assert_eq!(chip.read_register(Register::PC), Ok(after));
    chip.clear_breakpoint(after).unwrap();

    chip.run().unwrap();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(chip.halted(), Ok(None));
    // RAM changes while the program runs, and can be read meanwhile.
    let mut read = || {
        let mut data = [0; 0x500];
        chip.read_memory(0x2000_0000, &mut data).unwrap();
        data
    };
    let before = read();
    thread::sleep(Duration::from_millis(50));
    assert_ne!(before[..], read()[..]);
    assert_eq!(chip.halted(), Ok(None));

    chip.write_memory(0x2001_0001, &[1, 2, 3]).unwrap();
    assert_eq!(chip.halted(), Ok(None), "a write must not leave it halted");
    let mut back = [0; 3];
    chip.read_memory(0x2001_0001, &mut back).unwrap();
    assert_eq!(back, [1, 2, 3]);

    chip.halt().unwrap();
    assert_eq!(chip.halted(), Ok(Some(Halt::Request)));

    // The timer of the core goes on with the instructions, not with the time
    // that passes between two steps.
    let ticks = |chip: &mut Emulator| chip.read_u32(0xE000_E018).unwrap();
    let before = ticks(&mut chip);
    for _ in 0..10 {
        chip.step().unwrap();
        thread::sleep(Duration::from_millis(1));
    }
    let after = ticks(&mut chip);
    let whole = chip.read_u32(0xE000_E014).unwrap() + 1;
    let gone = (before + whole - after) % whole;
    assert!(gone < 1000, "{gone} of {whole} ticks for 10 instructions");

    chip.write_register(Register(5), 0x1234).unwrap();
    assert_eq!(chip.read_register(Register(5)), Ok(0x1234));
    // Two registers of the floating point unit share one in the emulator.
    chip.write_register(Register::float(2), 22).unwrap();
    chip.write_register(Register::float(3), 33).unwrap();
    assert_eq!(chip.read_register(Register::float(2)), Ok(22));
    assert_eq!(chip.read_register(Register::float(3)), Ok(33));
    let sp = chip.read_register(Register::SP);
    assert_eq!(chip.read_register(Register::MSP), sp);
}

/// Needs Espressif's QEMU and a program, named by `BLINKWRIGHT_ESP_ELF` and
/// `BLINKWRIGHT_ESP_CHIP`.
#[test]
fn controls_an_esp32() {
    let (Ok(elf), Ok(chip)) = (
        std::env::var("BLINKWRIGHT_ESP_ELF"),
        std::env::var("BLINKWRIGHT_ESP_CHIP"),
    ) else {
        return eprintln!("skipped: no program for an ESP32");
    };
    let mut chip = Emulator::open(&chip).unwrap();
    let core = chip.architecture();
    chip.program(elf.as_ref()).unwrap();
    for register in core.registers() {
        let value = chip.read_register(register);
        println!("{} {value:x?}", register.name());
    }
    let start = chip.read_register(core.pc()).unwrap();
    chip.step().unwrap();
    assert_ne!(chip.read_register(core.pc()).unwrap(), start);
    chip.run().unwrap();
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(chip.halted(), Ok(None));
    chip.halt().unwrap();
    println!("pc {:x?}", chip.read_register(core.pc()));
}
