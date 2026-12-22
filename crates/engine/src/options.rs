//! The option bytes and the protection of an STM32. Nothing here writes.

use api::{OptionByte, OptionBytes, OptionGroup};
use probe::{Probe, target};

use crate::{Result, error};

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
    Ok(answer(options))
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
    OptionByte {
        name: option.name,
        description: option.description,
        address: option.address,
        bit: option.bit,
        width: option.width,
        value: option.value,
        meaning: option.meaning,
    }
}
