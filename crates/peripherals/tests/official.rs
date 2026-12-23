//! Reads the files that come with STM32CubeProgrammer or STM32CubeIDE. Skipped without them.

use std::time::Instant;

use peripherals::{Device, best_file};

#[test]
fn reads_the_official_files_of_st() {
    let files = tools::register_files();
    let begin = Instant::now();
    // Other packages, such as the Pico SDK, bring files of their own chips.
    let Some(path) = best_file("STM32F407VG", &files) else {
        eprintln!("skipped: neither STM32CubeProgrammer nor STM32CubeIDE is installed");
        return;
    };
    let chip = Device::load(&path).unwrap();
    eprintln!("{} in {:?}", path.display(), begin.elapsed());
    let port = chip.peripheral("GPIOD").unwrap();
    assert_eq!(port.address, 0x4002_0C00);
    let mode = port.register("MODER").unwrap();
    assert_eq!(mode.field("MODER12").unwrap().mask(), 0x0300_0000);
    let serial = chip.peripheral("USART2").unwrap();
    assert!(serial.register("DR").unwrap().changes_when_read);
    assert!(!serial.register("SR").unwrap().changes_when_read);

    // All of them, when asked for: it takes a while.
    if std::env::var_os("ALL_CHIPS").is_some() {
        let mut risky = std::collections::BTreeMap::new();
        for file in &files {
            let device = Device::load(file).unwrap_or_else(|error| panic!("{error}"));
            assert!(device.peripherals.len() > 10, "{}", file.display());
            for peripheral in &device.peripherals {
                for register in &peripheral.registers {
                    if register.changes_when_read {
                        let name: String = peripheral
                            .name
                            .chars()
                            .filter(|c| !c.is_ascii_digit())
                            .collect();
                        *risky.entry((name, register.name.clone())).or_insert(0) += 1;
                    }
                }
            }
        }
        eprintln!("{} files, {risky:?}", files.len());
    }
}
