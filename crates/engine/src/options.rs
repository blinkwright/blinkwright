//! The option bytes and the protection of an STM32.

use std::path::PathBuf;

use api::{OptionByte, OptionBytes, OptionChoice, OptionGroup, OptionPlan};
use probe::{Probe, image, option_bytes, target};

use crate::{Result, error, option_plan};

pub(crate) fn read(probe: &mut dyn Probe) -> Result<OptionBytes> {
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
    let content = std::fs::read_to_string(&file)
        .map_err(|problem| crate::Error(format!("{}: {problem}", file.display())))?;
    let is_known = option_plan::is_known(id);
    let mut problem = None;
    let mut word = |address| {
        if !is_known || !option_bytes::is_register(address) {
            return probe.read_u32(address).ok();
        }
        let word = probe.read_option_word(address);
        word.inspect_err(|error| problem = Some(error.clone())).ok()
    };
    let options = peripherals::read_options(&content, &mut word)?;
    if let Some(problem) = problem {
        return Err(problem.into());
    }
    if options.groups.is_empty() {
        return error("the option bytes could not be read. Connect to the chip under reset");
    }
    let changes = probe.can_set_options();
    Ok(answer(options, |name| {
        changes && option_plan::may_change(id, name)
    }))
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
    let words = option_plan::words(before, plan, |address| Ok(probe.read_u32(address)?))?;
    for (address, from, to) in words {
        probe.set_option_word(address, from, to)?;
    }
    let after = read(probe)?;
    option_plan::verify(before, plan, &after)?;
    Ok(after)
}

fn answer(options: peripherals::Options, may_change: impl Fn(&str) -> bool) -> OptionBytes {
    let groups = options.groups.into_iter().map(|group| OptionGroup {
        name: group.name,
        options: group
            .options
            .into_iter()
            .map(|option| one(option, &may_change))
            .collect(),
    });
    OptionBytes {
        chip: options.chip,
        groups: groups.collect(),
        incomplete: options.incomplete,
    }
}

fn one(option: peripherals::OptionByte, may_change: &impl Fn(&str) -> bool) -> OptionByte {
    let choices = option.choices.into_iter();
    let choices = choices.filter(|(value, _)| !option_plan::is_for_ever(&option.name, *value));
    let choices = choices.map(|(value, meaning)| OptionChoice { value, meaning });
    OptionByte {
        changeable: may_change(&option.name),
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
