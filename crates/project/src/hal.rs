//! Every STM32 for which a project with ST's HAL can be written without
//! STM32CubeMX.

use std::sync::LazyLock;

/// Its first lines tell where the facts come from.
const TABLE: &str = include_str!("../data/stm32.txt");
const BOARDS: &str = include_str!("../data/boards.txt");
const RAM: u32 = 0x2000_0000;

pub struct Chip {
    /// Such as `STM32G071RB`, or `STM32L151CB-A` if two differ only by their end.
    pub name: String,
    /// For the command line, such as `stm32g071rb-hal`.
    pub id: String,
    pub label: String,
    /// The same for a project without ST's drivers, such as `stm32g071rb`.
    pub bare_id: String,
    pub bare_label: String,
    /// Such as `G0`.
    pub family: &'static str,
    /// Chooses the header of ST, such as `STM32G071xx`.
    pub device: &'static str,
    /// For the compiler, such as `cortex-m0plus`.
    pub cpu: &'static str,
    /// The unit for floating point, if it has one.
    pub unit: Option<&'static str>,
    pub flash_kib: u32,
    pub ram_kib: u32,
    pub ram_start: u32,
}

static CHIPS: LazyLock<Vec<Chip>> = LazyLock::new(|| read(TABLE));

pub fn chips() -> &'static [Chip] {
    &CHIPS
}

/// A board of ST with one of the chips.
pub struct Board {
    /// Such as `NUCLEO-G071RB`.
    pub name: &'static str,
    /// For the command line, such as `nucleo-g071rb-hal`.
    pub id: String,
    pub label: String,
    pub chip: &'static Chip,
    /// The pin of a light that can blink.
    pub light: Option<&'static str>,
    /// How it feeds the core, if the chip has a choice.
    supply: Option<String>,
}

static ALL_BOARDS: LazyLock<Vec<Board>> = LazyLock::new(|| {
    let lines = BOARDS.lines().filter(|line| !line.starts_with('#'));
    lines.filter_map(board).collect()
});

pub fn boards() -> &'static [Board] {
    &ALL_BOARDS
}

fn board(line: &'static str) -> Option<Board> {
    let mut words = line.split_whitespace();
    let (name, chip, light) = (words.next()?, words.next()?, words.next()?);
    Some(Board {
        name,
        id: format!("{}-hal", name.to_ascii_lowercase()),
        label: format!("{name} · HAL"),
        chip: chips().iter().find(|one| one.name == chip)?,
        light: Some(light).filter(|pin| *pin != "-"),
        supply: words.next().map(|name| format!(" USE_{name}")),
    })
}

fn read(table: &'static str) -> Vec<Chip> {
    let mut chips = Vec::new();
    let mut group = ("", "", None);
    for line in table.lines().filter(|line| !line.starts_with('#')) {
        let words = line.trim_matches(['[', ']']).split_whitespace();
        let words: Vec<&'static str> = words.collect();
        match words.as_slice() {
            [family, cpu, unit] => group = (family, cpu, Some(*unit).filter(|u| *u != "none")),
            [name, device, flash, ram, start @ ..] => {
                let start = start.first().and_then(|text| text.strip_prefix("0x"));
                let start = start.and_then(|text| u32::from_str_radix(text, 16).ok());
                chips.push(Chip {
                    name: (*name).into(),
                    id: format!("{}-hal", name.to_ascii_lowercase()),
                    label: format!("{name} · HAL"),
                    bare_id: name.to_ascii_lowercase(),
                    bare_label: format!("{name} · Empty"),
                    family: group.0,
                    device,
                    cpu: group.1,
                    unit: group.2,
                    flash_kib: flash.parse().unwrap_or_default(),
                    ram_kib: ram.parse().unwrap_or_default(),
                    ram_start: start.unwrap_or(RAM),
                });
            }
            _ => {}
        }
    }
    chips
}

impl Chip {
    /// For the debug probe, which does not know the end after the hyphen.
    pub fn part(&self) -> &str {
        self.name.split('-').next().unwrap_or(&self.name)
    }

    pub fn core(&self) -> &'static str {
        match self.cpu {
            "cortex-m0" => "Cortex-M0",
            "cortex-m0plus" => "Cortex-M0+",
            "cortex-m3" => "Cortex-M3",
            "cortex-m4" => "Cortex-M4",
            "cortex-m33" => "Cortex-M33",
            _ => "Cortex-M7",
        }
    }

    /// Whether a program can use the RAM at once. An STM32H7 first has to be told
    /// how its board feeds the core, which ST's drivers do.
    pub(crate) fn starts_alone(&self) -> bool {
        self.supply(None) == Some("")
    }

    /// Entries of the table with the interrupts. No chip of a family has more.
    pub(crate) fn vectors(&self) -> u32 {
        match self.cpu {
            "cortex-m33" | "cortex-m7" => 256,
            _ => 128,
        }
    }

    /// What the compiler needs after `-mcpu=`.
    pub(crate) fn compiler_words(&self) -> String {
        match self.unit {
            Some(unit) => format!("{} -mfpu={unit} -mfloat-abi=hard", self.cpu),
            None => self.cpu.into(),
        }
    }

    /// Of a chip with a second core, this is the one that starts.
    pub(crate) fn core_name(&self) -> &'static str {
        match self.device {
            "STM32WL54xx" | "STM32WL55xx" | "STM32WL5Mxx" => " CORE_CM4",
            _ => "",
        }
    }

    /// How the core of an STM32H7 gets its voltage. It must be said once before
    /// the RAM is used. With a switching supply, only the board tells the
    /// answer, and a wrong one can lock the debugger out.
    pub(crate) fn supply<'a>(&self, board: Option<&'a Board>) -> Option<&'a str> {
        if let Some(own) = board.and_then(|board| board.supply.as_deref()) {
            return Some(own);
        }
        let has_choice =
            matches!(self.device, "STM32H725xx" | "STM32H735xx") || self.device.ends_with("xxQ");
        match (self.family, has_choice) {
            ("H7", false) => Some(" USE_PWR_LDO_SUPPLY"),
            ("H7", true) => None,
            _ => Some(""),
        }
    }

    /// ST's file with the names of all interrupts.
    pub(crate) fn startup(&self) -> String {
        let device = self.device.to_ascii_lowercase();
        let is_double = self.family == "WB" || !self.core_name().is_empty();
        let end = if is_double { "_cm4" } else { "" };
        format!("startup_{device}{end}.s")
    }

    /// Parts of the drivers that ST's example switches on, although they do not
    /// compile for this chip.
    pub(crate) fn missing(&self) -> &'static [&'static str] {
        match self.device {
            "STM32U335xx" | "STM32U345xx" => &["ADC", "SAI"],
            "STM32U356xx" | "STM32U366xx" => &["MDF", "SAI"],
            "STM32WBA23xx" | "STM32WBA25xx" => &["HSEM", "TSC", "WWDG"],
            _ => &[],
        }
    }

    /// Room that the linker keeps free for the heap and the stack.
    pub(crate) fn reserve(&self) -> (&'static str, &'static str) {
        match self.ram_kib {
            0..=4 => ("0x0", "0x200"),
            _ => ("0x200", "0x400"),
        }
    }
}

/// A pin such as `PA5`, as its port and number.
pub(crate) fn pin(text: &str) -> Result<(char, u8), String> {
    let wrong = || format!("Name the pin of the light like PA5, not {text}.");
    let mut letters = text.trim().chars().map(|c| c.to_ascii_uppercase());
    let (Some('P'), Some(port @ 'A'..='K')) = (letters.next(), letters.next()) else {
        return Err(wrong());
    };
    let number = letters.collect::<String>();
    let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let number = number.parse().ok().filter(|n| is_number && *n < 16);
    let number: u8 = number.ok_or_else(wrong)?;
    if port == 'A' && [13, 14].contains(&number) {
        return Err("PA13 and PA14 belong to the debug probe. Name another pin.".into());
    }
    Ok((port, number))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{boards, chips, pin};

    #[test]
    fn the_table_has_all_families_and_only_sensible_chips() {
        let families: BTreeSet<_> = chips().iter().map(|chip| chip.family).collect();
        assert_eq!(families.len(), 22);
        let names: BTreeSet<_> = chips().iter().map(|chip| &chip.name).collect();
        assert_eq!(names.len(), chips().len());
        for chip in chips() {
            let name = &chip.name;
            assert!(
                chip.part().len() >= 11 && name.starts_with("STM32"),
                "{name}"
            );
            assert!((8..=4096).contains(&chip.flash_kib), "{name}");
            assert!((2..=3072).contains(&chip.ram_kib), "{name}");
            assert!(
                [0x2000, 0x2001, 0x2400].contains(&(chip.ram_start >> 16)),
                "{name}"
            );
            let line = match name.get(..9).unwrap() {
                "STM32F768" => "STM32F769",
                "STM32F778" => "STM32F779",
                line => line,
            };
            assert!(
                chip.device.starts_with(line),
                "{name} is not a {}",
                chip.device
            );
            assert!(tools::cube_package(chip.family).is_some(), "{name}");
        }
    }

    #[test]
    fn every_board_has_a_chip_and_a_pin() {
        let lines = super::BOARDS.lines().filter(|line| !line.starts_with('#'));
        assert_eq!(boards().len(), lines.count());
        let ids: BTreeSet<_> = boards().iter().map(|board| &board.id).collect();
        assert_eq!(ids.len(), boards().len());
        for board in boards() {
            assert!(
                board.light.is_none_or(|light| pin(light).is_ok()),
                "{}",
                board.name
            );
            let known = [" USE_PWR_DIRECT_SMPS_SUPPLY"];
            let supply = board.supply.as_deref();
            assert!(
                supply.is_none_or(|own| known.contains(&own)),
                "{}",
                board.name
            );
        }
        let find = |name: &str| boards().iter().find(|board| board.name == name).unwrap();
        assert_eq!(find("NUCLEO-G071RB").light, Some("PA5"));
        assert_eq!(find("NUCLEO-H7A3ZI-Q").chip.name, "STM32H7A3ZI-Q");
    }

    /// Those that Blinkwright has run on boards, from their data sheets.
    #[test]
    fn the_table_agrees_with_known_boards() {
        let find = |name: &str| {
            let chip = chips().iter().find(|chip| chip.name == name).unwrap();
            (chip.core(), chip.flash_kib, chip.ram_kib)
        };
        assert_eq!(find("STM32F031K6"), ("Cortex-M0", 32, 4));
        assert_eq!(find("STM32F401RE"), ("Cortex-M4", 512, 96));
        assert_eq!(find("STM32F446RE"), ("Cortex-M4", 512, 128));
        assert_eq!(find("STM32F103C8"), ("Cortex-M3", 64, 20));
    }

    /// From ST's linker scripts. A mistake here writes past the end of a memory.
    #[test]
    fn memories_with_a_gap_or_a_second_owner_are_not_joined() {
        let find = |name: &str| {
            let chip = chips().iter().find(|chip| chip.name == name).unwrap();
            (chip.flash_kib, chip.ram_kib, chip.ram_start)
        };
        // The tightly coupled memory and the others follow each other.
        assert_eq!(find("STM32F767ZI"), (2048, 512, 0x2000_0000));
        // The second half of the flash begins 512 KB later.
        assert_eq!(find("STM32H743ZG"), (512, 512, 0x2400_0000));
        assert_eq!(find("STM32H503CB"), (128, 32, 0x2000_0000));
        // The rest of the RAM is for the core of the radio.
        assert_eq!(find("STM32WB15CC"), (320, 12, 0x2000_0000));
        assert_eq!(find("STM32WB5MMG"), (1024, 192, 0x2000_0000));
        assert_eq!(find("STM32WBA64CG"), (1024, 192, 0x2000_0000));
    }

    #[test]
    fn a_pin_has_a_port_and_a_number() {
        assert_eq!(pin("pa5"), Ok(('A', 5)));
        assert_eq!(pin("PC13"), Ok(('C', 13)));
        for bad in ["", "A5", "PA", "PA16", "PZ1", "PA+5", "PA5;", "PA13"] {
            assert!(pin(bad).is_err(), "{bad}");
        }
    }
}
