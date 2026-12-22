//! The option bytes and the protection of an STM32.

use api::{OptionByte, OptionBytes, OptionChoice, OptionGroup, OptionPlan};
use probe::{Probe, target};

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
    let options = peripherals::read_options(&content, &mut |address| probe.read_u32(address).ok())?;
    if options.groups.is_empty() {
        return error("the option bytes could not be read. Connect to the chip under reset");
    }
    let changes = probe.can_set_options();
    Ok(answer(options, |name| {
        changes && option_plan::may_change(id, name)
    }))
}

/// Writes what the plan says, and looks whether the chip has it then. The
/// plan was made from `before`.
pub(crate) fn write(
    probe: &mut dyn Probe,
    before: &OptionBytes,
    plan: &OptionPlan,
) -> Result<OptionBytes> {
    let words = option_plan::words(before, plan, |address| Ok(probe.read_u32(address)?))?;
    for (address, value) in words {
        probe.set_option_word(address, value)?;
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
