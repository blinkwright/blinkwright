//! The option bytes and the protection of an STM32.

use std::{collections::HashMap, path::PathBuf};

use api::{OptionByte, OptionBytes, OptionChange, OptionChoice, OptionGroup, OptionPlan};
use probe::{Probe, image, option_bytes, target};

use crate::{
    Result, error,
    option_plan::{self, Way},
};

/// What a chip has, and how to find out what it would mean otherwise.
struct Look {
    bytes: OptionBytes,
    way: Way,
    /// The file of ST for this family.
    file: String,
    words: HashMap<u32, u32>,
}

const TRIES: usize = 20;

impl Look {
    /// The word with the protection always has a bit that is set.
    fn is_asleep(&self) -> bool {
        let mut all = self.bytes.groups.iter().flat_map(|group| &group.options);
        let protection =
            all.find(|option| ["RDP", "PRODUCT_STATE"].contains(&option.name.as_str()));
        protection.is_some_and(|option| self.words.get(&option.address) == Some(&0))
    }

    /// What ST says about another value of an option.
    fn explain(&self, option: &OptionByte, value: u32) -> Option<String> {
        let mask = u32::MAX >> (32 - option.width) << option.bit;
        let mut words = self.words.clone();
        let word = words.get_mut(&option.address)?;
        *word = *word & !mask | value << option.bit;
        let after =
            peripherals::read_options(&self.file, &mut |address| words.get(&address).copied());
        let groups = after.ok()?.groups;
        let mut all = groups.into_iter().flat_map(|group| group.options);
        let found = all.find(|one| {
            (&one.name, one.address, one.bit) == (&option.name, option.address, option.bit)
        });
        found?.meaning
    }
}

pub(crate) fn read(probe: &mut dyn Probe) -> Result<OptionBytes> {
    Ok(look(probe)?.bytes)
}

/// What a change would do, and what it is based on.
pub(crate) fn plan(
    probe: &mut dyn Probe,
    wanted: &[OptionChange],
) -> Result<(OptionBytes, OptionPlan)> {
    let look = look(probe)?;
    let can = match look.way {
        Way::Own => probe.can_set_options(),
        Way::Program => probe.has_option_tool(),
    };
    if !can {
        return error(
            "with this probe, option bytes can be changed only of an STM32F4. Use an ST-LINK for \
             other chips of ST",
        );
    }
    let explain = |option: &OptionByte, value| look.explain(option, value);
    let plan = option_plan::plan(&look.bytes, wanted, look.way, explain)?;
    Ok((look.bytes, plan))
}

/// While it sleeps or is reset, a chip answers with zeros or old words, and
/// without an error. So only what comes twice counts.
fn look(probe: &mut dyn Probe) -> Result<Look> {
    let mut last = look_once(probe)?;
    if last.way == Way::Own {
        return Ok(last);
    }
    for _ in 0..TRIES {
        let next = look_once(probe)?;
        if next.words == last.words && !next.is_asleep() {
            return Ok(next);
        }
        last = next;
    }
    error(
        "the option bytes cannot be read for certain now, because the chip sleeps or is reset \
         again and again. Halt it, or connect under reset",
    )
}

fn look_once(probe: &mut dyn Probe) -> Result<Look> {
    let id = target::identify(probe)?.device_id;
    let Some(id) = id.filter(|id| *id != 0) else {
        return error(
            "the chip does not tell which STM32 it is. Option bytes can be read from real STM32 \
             chips only",
        );
    };
    let Some(file) = tools::option_byte_file(id) else {
        return error(format!(
            "nothing describes the option bytes of a chip with the identifier {id:#05x}. If it is \
             an STM32, install the newest STM32CubeProgrammer"
        ));
    };
    let file_content = std::fs::read_to_string(&file)
        .map_err(|problem| crate::Error(format!("{}: {problem}", file.display())))?;
    let way = option_plan::way(id);
    let mut problem = None;
    let mut words = HashMap::new();
    let mut word = |address| {
        let word = if way == Way::Own && option_bytes::is_register(address) {
            let word = probe.read_option_word(address);
            word.inspect_err(|error| problem = Some(error.clone())).ok()
        } else {
            probe.read_u32(address).ok()
        };
        word.inspect(|word| {
            words.insert(address, *word);
        })
    };
    let options = peripherals::read_options(&file_content, &mut word)?;
    if let Some(problem) = problem {
        return Err(problem.into());
    }
    if options.groups.is_empty() {
        return error("the option bytes could not be read. Connect to the chip under reset");
    }
    let can = match way {
        Way::Own => probe.can_set_options(),
        Way::Program => probe.has_option_tool(),
    };
    let mut bytes = answer(options);
    let before = bytes.clone();
    let keys = option_plan::can_have_keys(id).then(|| key_status(probe, &before));
    let keys = keys.flatten();
    for option in bytes.groups.iter_mut().flat_map(|group| &mut group.options) {
        let opens = keys.is_some_and(|keys| option_plan::opens_without_key(&before, option, keys));
        if opens {
            // Level 0.5 is only for TrustZone.
            option.choices.retain(|choice| choice.value != 0x55);
        }
        let may = opens || option_plan::may_change(way, &before, option);
        option.changeable &= can && may && !option_plan::is_mixed_up(id, &option.name);
    }
    Ok(Look {
        bytes,
        way,
        file: file_content,
        words,
    })
}

/// Asleep, a chip would say that no key is set. So the word with the read
/// protection must still be there afterwards.
fn key_status(probe: &mut dyn Probe, bytes: &OptionBytes) -> Option<u32> {
    let mut all = bytes.groups.iter().flat_map(|group| &group.options);
    let address = all.find(|option| option.name == "RDP")?.address;
    let status = probe.read_u32(option_plan::KEY_STATUS).ok()?;
    let word = probe.read_u32(address).ok()?;
    (word != 0).then_some(status)
}

/// Refuses to write where the user has protected the flash. `files` are to be
/// written, or the whole flash is to be erased.
pub(crate) fn check_protection(probe: &mut dyn Probe, files: Option<&[PathBuf]>) -> Result<()> {
    let id = target::identify(probe).ok().and_then(|info| info.device_id);
    if !id.is_some_and(option_plan::is_known) {
        return Ok(());
    }
    // Asleep, the chip does not tell its option bytes.
    probe.halt()?;
    let control = probe.read_option_word(option_bytes::CONTROL)?;
    // The emulated chip has 1 MiB, but does not say so.
    let size = probe.read_u32(option_bytes::SIZE);
    let size = size.map_or(1024, |word| word >> 16);
    match files {
        None => option_bytes::check_erase(control, size)?,
        Some(files) => {
            for file in files {
                option_bytes::check_program(control, size, &image::parts(file)?)?;
            }
        }
    }
    Ok(())
}

/// Writes what the plan says, and looks whether the chip has it then. The
/// plan was made from `before`.
pub(crate) fn write(
    probe: &mut dyn Probe,
    before: &OptionBytes,
    plan: &OptionPlan,
) -> Result<OptionBytes> {
    let id = target::identify(probe)?.device_id;
    if id.is_some_and(option_plan::is_known) {
        let words = option_plan::words(before, plan, |address| Ok(probe.read_u32(address)?))?;
        for (address, from, to) in words {
            probe.set_option_word(address, from, to)?;
        }
    } else {
        // Asleep, a chip can answer with anything.
        probe.halt()?;
        if read(probe)? != *before {
            return error("the option bytes have changed in the meantime. Look at them again");
        }
        probe.set_options(&option_plan::names_for_st(plan))?;
    }
    let after = read(probe)?;
    option_plan::verify(before, plan, &after)?;
    Ok(after)
}

fn answer(options: peripherals::Options) -> OptionBytes {
    let groups = options.groups.into_iter().map(|group| OptionGroup {
        name: group.name,
        options: group.options.into_iter().map(one).collect(),
    });
    OptionBytes {
        chip: options.chip,
        groups: groups.collect(),
        incomplete: options.incomplete,
    }
}

fn one(option: peripherals::OptionByte) -> OptionByte {
    let choices = option.choices.into_iter();
    let choices = choices.filter(|(value, _)| !option_plan::is_for_ever(&option.name, *value));
    let choices = choices.map(|(value, meaning)| OptionChoice { value, meaning });
    OptionByte {
        changeable: option.writable,
        choices: choices.collect(),
        name: option.name,
        description: option.description,
        address: option.address,
        bit: option.bit,
        width: option.width,
        value: option.value,
        meaning: option.meaning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of a new chip in each of the variants that a file has.
    fn new_chips(content: &str) -> Vec<HashMap<u32, u32>> {
        let number = |text: &str| {
            let text = text.trim();
            match text.strip_prefix("0x") {
                Some(digits) => u32::from_str_radix(digits, 16).ok(),
                None => text.parse().ok(),
            }
        };
        let document = roxmltree::Document::parse(content).unwrap();
        let all = |name| document.descendants().filter(move |n| n.has_tag_name(name));
        let mut factory = HashMap::new();
        for field in all("Field") {
            let place = field.children().find(|n| n.has_tag_name("Parameters"));
            let address = place.and_then(|n| number(n.attribute("address")?));
            for bits in field.descendants().filter(|n| n.has_tag_name("Bit")) {
                let text = |name| {
                    let node = bits.children().find(|n| n.has_tag_name(name));
                    node.and_then(|n| n.text())
                };
                let open = match text("Name").unwrap_or_default().trim() {
                    "RDP" => 0xAA,
                    "PRODUCT_STATE" => 0xED,
                    // Set, the write protection can be changed.
                    name if name.starts_with("UNLOCK") => 1,
                    _ => text("DefaultVal").and_then(number).unwrap_or(0),
                };
                if let (Some(address), Some(bit)) = (address, text("BitOffset").and_then(number)) {
                    let word = factory.entry(address + bit / 32 * 4).or_insert(0);
                    *word |= open.checked_shl(bit % 32).unwrap_or(0);
                }
            }
        }
        for condition in all("ReadRegister") {
            if let Some(address) = condition.attribute("address").and_then(number) {
                factory.entry(address / 4 * 4).or_insert(0);
            }
        }
        let variants = all("Interface").filter(|n| n.attribute("name") != Some("Bootloader"));
        let variants = variants.flat_map(|n| n.children().filter(|n| n.is_element()));
        let mut chips: Vec<_> = variants
            .map(|variant| {
                let mut words = factory.clone();
                for n in variant
                    .descendants()
                    .filter(|n| n.has_tag_name("ReadRegister"))
                {
                    let [address, mask, value] = ["address", "mask", "value"]
                        .map(|name| n.attribute(name).and_then(number).unwrap_or(0));
                    let word = words.entry(address / 4 * 4).or_insert(0);
                    let shift = address % 4 * 8;
                    *word = *word & !(mask << shift) | value << shift;
                }
                words
            })
            .collect();
        chips.push(factory);
        chips
    }

    /// Looks at each family of ST, with each of its variants, as a new chip.
    #[test]
    fn no_file_of_st_offers_what_is_for_ever() {
        for path in tools::option_byte_files() {
            let content = std::fs::read_to_string(&path).unwrap();
            let id = path.file_stem().unwrap().to_string_lossy();
            // Some names have more behind the number, and no chip is looked up there.
            let number = id.rsplit_once("0x").map_or("", |(_, number)| number);
            let Ok(id) = u16::from_str_radix(number, 16) else {
                continue;
            };
            let mut seen = Vec::new();
            for words in new_chips(&content) {
                // The word of the keys lies beside the options, so it is not in the file.
                let mut read = |address| words.get(&address).copied();
                let Ok(options) = peripherals::read_options(&content, &mut read) else {
                    continue;
                };
                let names = changeable(id, &answer(options));
                if !seen.contains(&names) {
                    println!("{id:#05x} {}", names.join(" "));
                    seen.push(names);
                }
            }
            // Each of these families lost all its options once, because ST
            // lists them for each variant.
            let is_newer = option_plan::can_have_keys(id) || [0x474, 0x484].contains(&id);
            let can = |name: &str| seen.iter().any(|names| names.iter().any(|one| one == name));
            assert!(!is_newer || can("BOR_LEV") && can("IWDG_SW"), "{id:#x}");
            assert!(!option_plan::can_have_keys(id) || can("RDP"), "{id:#x}");
            assert!(id != 0x467 || can("BOR_EN") && !can("BORR_LEV"));
        }
    }

    fn changeable(id: u16, bytes: &OptionBytes) -> Vec<String> {
        let way = option_plan::way(id);
        let value = |name: &str| {
            let mut all = bytes.groups.iter().flat_map(|group| &group.options);
            all.find(|option| option.name == name)
                .map(|option| option.value)
        };
        let all = bytes.groups.iter().flat_map(|group| &group.options);
        let can = |option: &&OptionByte| {
            let opens =
                option_plan::can_have_keys(id) && option_plan::opens_without_key(bytes, option, 0);
            let is_mixed_up = option_plan::is_mixed_up(id, &option.name);
            let may = opens || option_plan::may_change(way, bytes, option);
            option.changeable && may && !is_mixed_up
        };
        let mut names = Vec::new();
        for option in all.filter(can) {
            let is_for_ever = |choice: &OptionChoice| choice.value == 0xCC;
            assert!(option.name != "RDP" || !option.choices.iter().any(is_for_ever));
            names.push(option.name.clone());
        }
        for lock in ["TZEN", "BOOT_LOCK"] {
            let is_set = value(lock) == Some(1);
            assert!(!is_set || !names.contains(&"RDP".into()), "{id:#x} {lock}");
        }
        for name in [
            "PRODUCT_STATE",
            "BOOT_LOCK",
            "TZEN",
            "SECURITY",
            "PCROP_RDP",
        ] {
            assert!(!names.contains(&name.into()), "{id:#x} {name}");
        }
        names
    }
}
