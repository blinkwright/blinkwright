//! Where MCUboot keeps the program that runs, and the one that waits.

use std::{fs, ops::Range, path::Path};

use crate::system::{main_output, setting};

/// In these ways of MCUboot, no program is put in the place of another one.
const NO_SWAP: [&str; 7] = [
    "SINGLE_APP",
    "DIRECT_XIP",
    "DIRECT_XIP_WITH_REVERT",
    "RAM_LOAD",
    "RAM_LOAD_WITH_REVERT",
    "FIRMWARE_UPDATER",
    "SINGLE_APP_RAM_LOAD",
];

/// The addresses of both slots, the one that runs first. The second is left out
/// if it lies in another memory. Empty if the build has no such bootloader.
pub fn slots(build: &Path) -> Vec<Range<u32>> {
    let output = main_output(build);
    let value = |name: &str| setting(&output.join(".config"), &format!("CONFIG_{name}"));
    let is_on = |name: &str| value(name).as_deref() == Some("y");
    let is_way = |way: &&str| is_on(&format!("MCUBOOT_BOOTLOADER_MODE_{way}"));
    if !is_on("BOOTLOADER_MCUBOOT") || NO_SWAP.iter().any(is_way) {
        return Vec::new();
    }
    let read = |file: &Path| fs::read_to_string(file).unwrap_or_default();
    if is_on("PARTITION_MANAGER_ENABLED") {
        return of_manager(&read(&build.join("partitions.yml")));
    }
    let base = value("FLASH_BASE_ADDRESS").and_then(|text| number(&text));
    let slots = of_tree(&read(&output.join("zephyr.dts")));
    let moved = |slot: Range<u32>| {
        let base = base?;
        Some(base.checked_add(slot.start)?..base.checked_add(slot.end)?)
    };
    slots.into_iter().map_while(moved).collect()
}

fn number(text: &str) -> Option<u32> {
    match text.trim().strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.trim().parse().ok(),
    }
}

fn range(start: u32, size: u32) -> Option<Range<u32>> {
    Some(start..start.checked_add(size)?).filter(|slot| !slot.is_empty())
}

/// From the finished devicetree, counted from the start of the flash.
fn of_tree(text: &str) -> Vec<Range<u32>> {
    let after = |label: &str| Some(text.split_once(&format!("{label}: "))?.1);
    let place = |node: &str| {
        let node = &node[..node.find('}')?];
        let cells = node.split_once("reg = <")?.1.split_once('>')?.0;
        let mut cells = cells.split_whitespace().map(number);
        range(cells.next()??, cells.next()??)
    };
    let Some(first) = after("slot0_partition") else {
        return Vec::new();
    };
    let second = after("slot1_partition").filter(|second| {
        // Both lie in one memory if the nodes stand side by side.
        let between = first.len().checked_sub(second.len());
        between.is_some_and(|length| are_beside(&first[..length]))
    });
    let both = [Some(first), second];
    both.into_iter().map_while(|node| place(node?)).collect()
}

fn are_beside(between: &str) -> bool {
    let mut depth = 0;
    for letter in between.chars() {
        match letter {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// From the file of Nordic's Partition Manager, which older versions of the
/// nRF Connect SDK use in place of the devicetree.
fn of_manager(text: &str) -> Vec<Range<u32>> {
    let place = |name: &str| {
        let mut lines = text.lines();
        lines.find(|line| line.trim_end() == format!("{name}:"))?;
        let lines: Vec<_> = lines.take_while(|line| line.starts_with(' ')).collect();
        let value = |key: &str| lines.iter().find_map(|line| line.trim().strip_prefix(key));
        if value("region:")?.trim() != "flash_primary" {
            return None;
        }
        range(number(value("address:")?)?, number(value("size:")?)?)
    };
    let names = ["mcuboot_primary", "mcuboot_secondary"];
    names.into_iter().map_while(place).collect()
}

#[cfg(test)]
mod tests {
    use super::{of_manager, of_tree, slots};
    use std::fs;

    const FIRST: &str = "slot0_partition: partition@c000 {\n label = \"image-0\"; /* line 1 */\n reg = < 0xc000 0x37000 >; /* line 2 */\n};\n";
    const SECOND: &str = "slot1_partition: partition@43000 {\n reg = < 0x43000 0x37000 >;\n};\n";

    #[test]
    fn finds_both_slots_only_in_one_memory() {
        let same = format!("flash@0 {{ partitions {{\n{FIRST}{SECOND}}}; }};");
        let both = [0xc000..0x43000, 0x43000..0x7a000];
        assert_eq!(of_tree(&same), both);
        let other = format!("flash@0 {{\n{FIRST}}};\nqspi@0 {{\n{SECOND}}};");
        assert_eq!(of_tree(&other), both[..1]);
        assert!(of_tree("flash@0 { };").is_empty());
    }

    #[test]
    fn reads_the_file_of_the_partition_manager() {
        let part = |name: &str, address: &str, region: &str| {
            format!("{name}:\n  address: {address}\n  region: {region}\n  size: 0x37000\n")
        };
        let first = part("mcuboot_primary", "0xc000", "flash_primary");
        let pad = part("mcuboot_primary_app", "0xc200", "flash_primary");
        let inside = part("mcuboot_secondary", "0x43000", "flash_primary");
        let outside = part("mcuboot_secondary", "0x0", "external_flash");
        let both = [0xc000..0x43000, 0x43000..0x7a000];
        assert_eq!(of_manager(&format!("{pad}{first}{inside}")), both);
        assert_eq!(of_manager(&format!("{first}{outside}")), both[..1]);
    }

    #[test]
    fn knows_the_address_of_the_flash_and_the_way_of_the_bootloader() {
        let build = std::env::temp_dir().join(format!("blinkwright-slots-{}", std::process::id()));
        fs::create_dir_all(build.join("zephyr")).unwrap();
        fs::write(build.join("zephyr/zephyr.dts"), format!("{FIRST}{SECOND}")).unwrap();
        let with = |options: &str| {
            let text = format!("CONFIG_FLASH_BASE_ADDRESS=0x8000000\n{options}");
            fs::write(build.join("zephyr/.config"), text).unwrap();
            slots(&build)
        };
        let both = [0x800c000..0x8043000, 0x8043000..0x807a000];
        let mcuboot = "CONFIG_BOOTLOADER_MCUBOOT=y\n";
        assert_eq!(with(mcuboot), both);
        assert!(with("").is_empty());
        let direct = format!("{mcuboot}CONFIG_MCUBOOT_BOOTLOADER_MODE_DIRECT_XIP=y\n");
        assert!(with(&direct).is_empty());
        fs::remove_dir_all(build).unwrap();
    }
}
