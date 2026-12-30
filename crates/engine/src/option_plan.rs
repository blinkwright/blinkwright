//! What a change of option bytes would do, before it is done.
//!
//! Only what is known to be reversible is allowed. Everything else is refused,
//! also if ST's program can change it.

use std::hash::{DefaultHasher, Hash, Hasher};

use api::{
    EffectKind, OptionByte, OptionBytes, OptionChange, OptionEffect, OptionPlan, OptionStep,
};

use crate::{Result, error};

const READ_PROTECTION: &str = "RDP";
const OPEN: u32 = 0xAA;
const PROTECTED: u32 = 0xBB;
/// Level 1 in the files of ST for the families with TrustZone.
const PROTECTED_LATER: u32 = 0xDC;
/// The state of a new STM32H5 or a later family with states.
const OPEN_PRODUCT: u32 = 0xED;
const LOCKED: u32 = 0xCC;
/// The STM32F4, whose option bytes ST describes in the same way for all chips.
const FAMILY: [u16; 10] = [
    0x413, 0x419, 0x421, 0x423, 0x431, 0x433, 0x434, 0x441, 0x458, 0x463,
];
const WRITE_PROTECTION: [&str; 3] = ["WRP0", "nWRP0", "nWRP12"];

/// Whether this is an STM32F4. Its write protection has a bit for each sector,
/// and a cleared one protects.
pub(crate) fn is_known(device_id: u16) -> bool {
    FAMILY.contains(&device_id)
}

/// ST's file for the STM32G0B1 has the names of these two the wrong way round.
/// Its headers and all other STM32G0 say so. The program would set the other
/// one, and reading back with the same file would not show it.
pub(crate) fn is_mixed_up(device_id: u16, name: &str) -> bool {
    device_id == 0x467 && ["BORR_LEV", "BORF_LEV"].contains(&name)
}

/// Whether an option of this chip may be changed at all.
pub(crate) fn may_change(chip: &OptionBytes, option: &OptionByte) -> bool {
    let name = option.name.as_str();
    // Such a chip can be past the state in which a debugger may change it back.
    if value(chip, "PRODUCT_STATE").is_some_and(|state| state != OPEN_PRODUCT) {
        return false;
    }
    if name == READ_PROTECTION {
        return is_simple_protection(chip, option);
    }
    let short = short(name);
    let is_harmless = HARMLESS.iter().any(|start| short.starts_with(start));
    is_harmless || is_write_protection(name) && !is_locked_further(chip, &["UNLOCK"])
}

/// The beginnings of the names, without their underscores.
/// ST writes the same option in several ways.
const HARMLESS: [&str; 14] = [
    "BORLEV", "BOREN", "BORFLEV", "BORRLEV", "WDGSW", "WWDGSW", "IWDGSW", "IWDG1SW", "IWDG2SW",
    "IWDGST", "IWDG1ST", "IWDGFZ", "NRSTST", "NRSTSHDW",
];
/// With one of these set, a protected chip may never open again, or ST has a
/// protection of another kind for it.
const LOCKS: [&str; 6] = [
    "BOOTLOCK",
    "TZEN",
    "SECURITY",
    "SECSIZE",
    "OEM",
    "PRODUCTSTATE",
];

fn short(name: &str) -> String {
    name.replace('_', "").to_uppercase()
}

fn all(chip: &OptionBytes) -> impl Iterator<Item = &OptionByte> {
    chip.groups.iter().flat_map(|group| &group.options)
}

fn has_locks(chip: &OptionBytes) -> bool {
    all(chip).any(|other| {
        let short = short(&other.name);
        other.value != 0 && (short == "ESE" || LOCKS.iter().any(|lock| short.contains(lock)))
    })
}

/// Levels 0, 1 and 2 as in most families, and nothing that makes level 1 worse.
fn is_simple_protection(chip: &OptionBytes, option: &OptionByte) -> bool {
    let has = |value| option.choices.iter().any(|choice| choice.value == value);
    let is_usual = option.width == 8 && has(OPEN) && has(PROTECTED) && option.choices.len() <= 3;
    is_usual && !has_locks(chip) && !chip.incomplete
}

/// Families with TrustZone, whose level 1 opens again like that of the others
/// while TrustZone is off and nobody has set a key. Compared with the drivers
/// and headers of ST: STM32U3, U5, L5 and WBA.
const WITH_KEYS: [u16; 13] = [
    0x42A, 0x42B, 0x42C, 0x42D, 0x454, 0x455, 0x476, 0x481, 0x482, 0x472, 0x492, 0x4B0, 0x4B2,
];
/// The status of their flash. Two bits tell that a key is set, and an STM32L5
/// has no keys and zeros there.
pub(crate) const KEY_STATUS: u32 = 0x4002_2020;
const KEYS: u32 = 0b11 << 18;

pub(crate) fn can_have_keys(device_id: u16) -> bool {
    WITH_KEYS.contains(&device_id)
}

/// Whether the read protection of such a family opens again. `status` is the
/// word at [`KEY_STATUS`].
pub(crate) fn opens_without_key(chip: &OptionBytes, option: &OptionByte, status: u32) -> bool {
    option.name == READ_PROTECTION
        && option.width == 8
        && level_1(option) == PROTECTED_LATER
        && status & KEYS == 0
        && value(chip, "TZEN") == Some(0)
        && !has_locks(chip)
        && !chip.incomplete
}

/// Every value but those of the other levels is level 1. ST's program knows
/// only the one in its file.
fn level_1(option: &OptionByte) -> u32 {
    let has = |value| option.choices.iter().any(|choice| choice.value == value);
    if has(PROTECTED_LATER) && !has(PROTECTED) {
        PROTECTED_LATER
    } else {
        PROTECTED
    }
}

/// Such as `WRP0`, `nWRP8`, `WRP1A_STRT` or `WRPA_PEND`.
fn is_write_protection(name: &str) -> bool {
    let rest = name.trim_start_matches('n').strip_prefix("WRP");
    rest.is_some_and(|rest| {
        let (start, end) = rest.split_once('_').unwrap_or((rest, ""));
        let number = start.trim_end_matches(['A', 'B']);
        !start.is_empty()
            && number.len() + 1 >= start.len()
            && number.chars().all(|c| c.is_ascii_digit())
            && ["", "STRT", "END", "PSTRT", "PEND"].contains(&end)
    })
}

/// Whether a bit that opens something is cleared.
fn is_locked_further(chip: &OptionBytes, starts: &[&str]) -> bool {
    all(chip).any(|other| {
        other.value == 0
            && starts
                .iter()
                .any(|start| short(&other.name).starts_with(start))
    })
}

/// Values that nobody shall even be offered.
pub(crate) fn is_for_ever(name: &str, value: u32) -> bool {
    name == READ_PROTECTION && value == LOCKED
}

/// `explain` tells what an option would do with another value. `known` is
/// whether [`is_known`] says so.
pub(crate) fn plan(
    now: &OptionBytes,
    wanted: &[OptionChange],
    known: bool,
    explain: impl Fn(&OptionByte, u32) -> Option<String>,
) -> Result<OptionPlan> {
    if value(now, READ_PROTECTION) == Some(LOCKED) {
        return error("protection level 2 is active. Nothing can change this chip any more");
    }
    let mut steps: Vec<OptionStep> = Vec::new();
    for change in wanted {
        let option = find(now, &change.name)?;
        check(now, option, change.value)?;
        if steps.iter().any(|step| step.name == option.name) {
            return error(format!("{} is there twice", option.name));
        }
        if option.value != change.value {
            let mut step = step(option, change.value, known);
            step.to_meaning = step.to_meaning.or_else(|| explain(option, change.value));
            steps.push(step);
        }
    }
    if steps.is_empty() {
        return error("the option bytes have these values already");
    }
    let protection = steps.iter().find(|step| step.name == READ_PROTECTION);
    if protection.is_some() && steps.len() > 1 {
        return error("change the read protection alone, without other option bytes");
    }
    let target = protection.map(|step| step.to);
    let back = steps.iter().map(|step| OptionChange {
        name: step.name.clone(),
        value: step.from,
    });
    Ok(OptionPlan {
        confirm: code(now, &steps),
        effects: effects(&steps, known),
        erases: target == Some(OPEN),
        // A chip that was protected does not get its program back.
        back: back.collect(),
        back_erases: target.is_some_and(|level| level != OPEN),
        steps,
    })
}

fn find<'a>(now: &'a OptionBytes, name: &str) -> Result<&'a OptionByte> {
    let all = now.groups.iter().flat_map(|group| &group.options);
    let mut found = all.filter(|option| option.name.eq_ignore_ascii_case(name));
    match (found.next(), found.next()) {
        (Some(option), None) => Ok(option),
        (None, _) => error(format!("this chip has no option byte `{name}`")),
        _ => error(format!(
            "`{name}` is there more than once, so it stays as it is"
        )),
    }
}

fn value(now: &OptionBytes, name: &str) -> Option<u32> {
    find(now, name).ok().map(|option| option.value)
}

fn check(now: &OptionBytes, option: &OptionByte, value: u32) -> Result<()> {
    let name = &option.name;
    if !option.changeable {
        return error(format!(
            "{name} cannot be changed with Blinkwright, because it is not known to be reversible"
        ));
    }
    if u64::from(value) >= 1 << option.width {
        return error(format!(
            "{value:#x} does not fit into the {} bits of {name}",
            option.width
        ));
    }
    if name == READ_PROTECTION {
        return match value {
            _ if value == OPEN || value == level_1(option) => Ok(()),
            LOCKED => error(
                "0xCC is protection level 2. It locks the chip for ever, so Blinkwright never \
                 sets it",
            ),
            _ => error(format!(
                "use 0xAA for no protection, or {:#04X} for level 1",
                level_1(option)
            )),
        };
    }
    // With PCROP the same bits mean the opposite, and there is no simple way back.
    let has_pcrop = ["SPRMOD", "WPRMOD"]
        .iter()
        .any(|mode| self::value(now, mode).is_some_and(|mode| mode != 0));
    if is_write_protection(name) && has_pcrop {
        return error("PCROP is active, so the write protection stays as it is");
    }
    Ok(())
}

fn step(option: &OptionByte, to: u32, known: bool) -> OptionStep {
    let named = option.choices.iter().find(|choice| choice.value == to);
    OptionStep {
        name: option.name.clone(),
        width: option.width,
        from: option.value,
        to,
        from_meaning: option.meaning.clone(),
        to_meaning: named
            .map(|choice| choice.meaning.clone())
            .or_else(|| protected_parts(option, to).filter(|_| known)),
    }
}

/// A cleared bit protects one part. The number in the name is that of the first.
fn protected_parts(option: &OptionByte, value: u32) -> Option<String> {
    if !WRITE_PROTECTION.contains(&option.name.as_str()) {
        return None;
    }
    let digits = option
        .name
        .trim_start_matches(|c: char| !c.is_ascii_digit());
    let first: u32 = digits.parse().ok()?;
    let parts = (0..option.width).filter(|bit| value >> bit & 1 == 0);
    let parts: Vec<_> = parts.map(|bit| (first + bit).to_string()).collect();
    Some(match parts.as_slice() {
        [] => "nothing is write-protected".into(),
        parts => format!("write-protected: {}", parts.join(", ")),
    })
}

/// What is lost comes first.
fn effects(steps: &[OptionStep], known: bool) -> Vec<OptionEffect> {
    use EffectKind::{Loss, Note, Warning};
    let mut list = Vec::new();
    for step in steps {
        let name = short(&step.name);
        list.push(match (step.name.as_str(), step.to) {
            (READ_PROTECTION, OPEN) => (
                Loss,
                "The whole flash is erased",
                "The program is lost and must be written again.",
            ),
            (READ_PROTECTION, _) => (
                Loss,
                "The only way back erases the whole flash",
                "Until then, nobody can read the flash with a debugger.",
            ),
            (_, 0)
                if name.ends_with("WDGSW") || name.starts_with("IWDG") && name.ends_with("SW") =>
            {
                (
                    Warning,
                    "The watchdog runs from the start",
                    "A program that does not serve it is reset again and again.",
                )
            }
            (name, to) if is_write_protection(name) && (!known || to & step.from != step.from) => (
                Warning,
                "Protected sectors cannot be programmed",
                "Not until the protection is removed again.",
            ),
            _ if name.starts_with("BOR") => (
                Warning,
                "Check the supply voltage",
                "Below the new level the chip stays in reset.",
            ),
            _ => continue,
        });
    }
    let protects = |step: &OptionStep| step.name == READ_PROTECTION && step.to != OPEN;
    if !known && steps.iter().any(protects) {
        list.push((
            Note,
            "The program may need new power",
            "If it does not start, switch the board off and on.",
        ));
    }
    list.push((Note, "The chip is reset", "The program waits at its start."));
    let effect = |(kind, headline, detail): (EffectKind, &str, &str)| OptionEffect {
        kind,
        headline: headline.into(),
        detail: detail.into(),
    };
    list.into_iter().map(effect).collect()
}

/// Belongs to this change of these option bytes. Another state gives another
/// code, so nobody confirms what they have not seen.
fn code(now: &OptionBytes, steps: &[OptionStep]) -> String {
    let mut hasher = DefaultHasher::new();
    now.chip.hash(&mut hasher);
    for option in now.groups.iter().flat_map(|group| &group.options) {
        (&option.name, option.address, option.bit, option.value).hash(&mut hasher);
    }
    for step in steps {
        (&step.name, step.to).hash(&mut hasher);
    }
    format!("{:08x}", hasher.finish() as u32)
}

/// Refuses what the user has not said yes to.
pub(crate) fn check_yes(plan: &OptionPlan, confirm: &str, erase: bool) -> Result<()> {
    if plan.confirm != confirm {
        return error(
            "this change was not confirmed, or the option bytes are not those of the plan any \
             more. Nothing was changed. Make a new plan",
        );
    }
    if plan.erases && !erase {
        return error(
            "this erases the whole flash, and that was not confirmed. Nothing was changed",
        );
    }
    Ok(())
}

/// Adds what the change could do to the probe. Whoever confirms must have seen
/// it, so the code becomes another one.
pub(crate) fn warn_of_probe(plan: &mut OptionPlan, detail: String) {
    let mut hasher = DefaultHasher::new();
    (&plan.confirm, &detail).hash(&mut hasher);
    plan.confirm = format!("{:08x}", hasher.finish() as u32);
    let warning = OptionEffect {
        kind: EffectKind::Warning,
        headline: "The probe may get other firmware".into(),
        detail,
    };
    // What is lost stays first.
    let is_loss = |effect: &&OptionEffect| effect.kind == EffectKind::Loss;
    let losses = plan.effects.iter().take_while(is_loss).count();
    plan.effects.insert(losses, warning);
}

/// The program of ST has a name of its own for each protected part, such as
/// `WRP3` for a bit of `WRP0`. It ignores the value of all of them together,
/// without an error.
pub(crate) fn names_for_st(plan: &OptionPlan) -> Vec<(String, u32)> {
    let mut list = Vec::new();
    for step in &plan.steps {
        let start = step.name.trim_end_matches(|c: char| c.is_ascii_digit());
        let first = step.name[start.len()..].parse::<u32>();
        match first {
            Ok(first) if is_write_protection(&step.name) => {
                let changed = (0..step.width).filter(|bit| (step.from ^ step.to) >> bit & 1 != 0);
                list.extend(
                    changed.map(|bit| (format!("{start}{}", first + bit), step.to >> bit & 1)),
                );
            }
            _ => list.push((step.name.clone(), step.to)),
        }
    }
    list
}

/// Compares all option bytes, also those that should have stayed. A chip that
/// loses its read protection may take other protections away with it.
pub(crate) fn verify(before: &OptionBytes, plan: &OptionPlan, after: &OptionBytes) -> Result<()> {
    for option in all(before) {
        let step = plan.steps.iter().find(|step| step.name == option.name);
        if step.is_none() && plan.erases {
            continue;
        }
        let wanted = step.map_or(option.value, |step| step.to);
        let same = |other: &&OptionByte| {
            (&other.name, other.address, other.bit) == (&option.name, option.address, option.bit)
        };
        let found = all(after).find(same).map(|option| option.value);
        if found != Some(wanted) {
            let found = found.map_or_else(|| "nothing".into(), |value| format!("{value:#x}"));
            return error(format!(
                "{} should be {wanted:#x} now, but the chip has {found}. Do not switch it off, \
                 and look at the option bytes",
                option.name
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use api::{OptionChoice, OptionGroup};

    use super::*;

    const FACTORY: u32 = 0x0FFF_AAED;

    /// Like an STM32F401RE.
    fn chip(word: u32) -> OptionBytes {
        let option = |name: &str, bit: u32, width: u32| OptionByte {
            name: name.into(),
            description: String::new(),
            address: 0x4002_3C14,
            bit,
            width,
            value: word >> bit & u32::MAX >> (32 - width),
            meaning: None,
            choices: [(OPEN, "Level 0"), (PROTECTED, "Level 1")]
                .map(|(value, meaning)| OptionChoice {
                    value,
                    meaning: meaning.into(),
                })
                .to_vec(),
            changeable: false,
        };
        let chip = OptionBytes {
            chip: "STM32F401xD/E".into(),
            groups: vec![OptionGroup {
                name: "All".into(),
                options: vec![
                    option("RDP", 8, 8),
                    option("SPRMOD", 31, 1),
                    option("BOR_LEV", 2, 2),
                    option("WDG_SW", 5, 1),
                    option("WRP0", 16, 8),
                ],
            }],
            incomplete: false,
        };
        allowed(chip)
    }

    fn allowed(mut chip: OptionBytes) -> OptionBytes {
        let before = chip.clone();
        for option in chip.groups.iter_mut().flat_map(|group| &mut group.options) {
            option.changeable = may_change(&before, option);
        }
        chip
    }

    /// Like most families: the names and values are those of ST.
    fn other(list: &[(&str, u32, u32)]) -> OptionBytes {
        let option = |(bit, (name, width, value)): (usize, &(&str, u32, u32))| OptionByte {
            name: (*name).into(),
            description: String::new(),
            address: 0x4002_2020 + 4 * bit as u32,
            bit: 0,
            width: *width,
            value: *value,
            meaning: None,
            choices: [OPEN, PROTECTED]
                .map(|value| OptionChoice {
                    value,
                    meaning: String::new(),
                })
                .to_vec(),
            changeable: false,
        };
        let chip = OptionBytes {
            chip: "Other".into(),
            groups: vec![OptionGroup {
                name: "All".into(),
                options: list.iter().enumerate().map(option).collect(),
            }],
            incomplete: false,
        };
        allowed(chip)
    }

    fn plan(now: &OptionBytes, wanted: &[OptionChange]) -> Result<OptionPlan> {
        super::plan(now, wanted, true, |_, _| None)
    }

    #[test]
    fn other_families_change_only_what_is_harmless() {
        let names = |chip: &OptionBytes| {
            let can = all(chip).filter(|option| option.changeable);
            can.map(|option| option.name.clone()).collect::<Vec<_>>()
        };
        let chip = other(&[
            ("RDP", 8, 0xAA),
            ("BOR_LEV", 3, 0),
            ("IWDG_SW", 1, 1),
            ("nRST_SHDW", 1, 1),
            ("WRP1A_STRT", 7, 0x7F),
            ("nWRP8", 4, 0xF),
            ("nBOOT0", 1, 1),
            ("PCROP_RDP", 1, 0),
            ("WRPSGn1", 32, 0),
            ("WRP1SGn1", 32, 0),
            ("WRPB_PEND", 7, 0),
            ("BOOT_LOCK", 1, 0),
        ]);
        let can = [
            "RDP",
            "BOR_LEV",
            "IWDG_SW",
            "nRST_SHDW",
            "WRP1A_STRT",
            "nWRP8",
            "WRPB_PEND",
        ];
        assert_eq!(names(&chip), can);
        let refuse = super::plan(&chip, &change(&[("RDP", 0xCC)]), false, |_, _| None);
        assert!(refuse.unwrap_err().to_string().contains("for ever"));
        let plan = super::plan(&chip, &change(&[("BOR_LEV", 1)]), false, |_, _| {
            Some("2.0 V".into())
        });
        let plan = plan.unwrap();
        assert_eq!(plan.steps[0].to_meaning.as_deref(), Some("2.0 V"));
    }

    #[test]
    fn names_each_protected_part_for_the_program_of_st() {
        let chip = other(&[("nWRP8", 4, 0b1101), ("WRP1A_END", 7, 1), ("BOR_LEV", 3, 0)]);
        let wanted = change(&[("nWRP8", 0b0110), ("WRP1A_END", 9), ("BOR_LEV", 2)]);
        let plan = super::plan(&chip, &wanted, false, |_, _| None).unwrap();
        let names = names_for_st(&plan);
        let names: Vec<_> = names
            .iter()
            .map(|(name, to)| (name.as_str(), *to))
            .collect();
        let parts = [("nWRP8", 0), ("nWRP9", 1), ("nWRP11", 0)];
        assert_eq!(
            names,
            [&parts[..], &[("WRP1A_END", 9), ("BOR_LEV", 2)]].concat()
        );
    }

    #[test]
    fn a_chip_with_trustzone_is_protected_only_if_it_opens_without_a_key() {
        let opens = |list: &[(&str, u32, u32)], status| {
            let mut chip = other(list);
            chip.groups[0].options[0].choices = [OPEN, PROTECTED_LATER]
                .map(|value| OptionChoice {
                    value,
                    meaning: String::new(),
                })
                .to_vec();
            opens_without_key(&chip, &chip.groups[0].options[0], status)
        };
        let new = [("RDP", 8, OPEN), ("TZEN", 1, 0), ("BOOT_LOCK", 1, 0)];
        assert!(opens(&new, 0) && opens(&new, 1));
        assert!(!opens(&new, 1 << 18) && !opens(&new, 1 << 19));
        assert!(!opens(&[("RDP", 8, OPEN), ("TZEN", 1, 1)], 0));
        assert!(!opens(&[("RDP", 8, OPEN)], 0), "TrustZone is not known");
        let locked = [("RDP", 8, OPEN), ("TZEN", 1, 0), ("BOOT_LOCK", 1, 1)];
        assert!(!opens(&locked, 0));

        let mut chip = other(&new);
        let option = &mut chip.groups[0].options[0];
        (option.changeable, option.choices[1].value) = (true, PROTECTED_LATER);
        let plan = |value| {
            super::plan(&chip, &change(&[("RDP", value)]), false, |_, _| None)
                .map_err(|error| error.to_string())
        };
        let protected = plan(PROTECTED_LATER).unwrap();
        assert!(protected.back_erases && !protected.erases);
        assert!(plan(PROTECTED).unwrap_err().contains("0xDC"));
        assert!(plan(0x55).unwrap_err().contains("0xDC"));
        assert!(plan(LOCKED).unwrap_err().contains("for ever"));
    }

    #[test]
    fn a_product_that_is_not_open_stays_as_it_is() {
        for (state, can) in [(OPEN_PRODUCT, true), (0x17, false), (0x72, false)] {
            let chip = other(&[("PRODUCT_STATE", 8, state), ("BOR_LEV", 2, 0)]);
            assert_eq!(chip.groups[0].options[1].changeable, can, "{state:#x}");
            assert!(!chip.groups[0].options[0].changeable);
        }
    }

    #[test]
    fn a_protection_that_may_never_open_again_stays_as_it_is() {
        for lock in [
            "BOOT_LOCK",
            "BOOT_lOCK",
            "TZEN",
            "SECURITY",
            "SEC_SIZE1",
            "ESE",
        ] {
            let chip = other(&[("RDP", 8, 0xAA), (lock, 1, 1)]);
            assert!(all(&chip).all(|option| !option.changeable), "{lock}");
        }
        let mut five_levels = other(&[("RDP", 8, 0xAA)]);
        for value in [0x55, 0xDC] {
            five_levels.groups[0].options[0].choices.push(OptionChoice {
                value,
                meaning: String::new(),
            });
        }
        assert!(!may_change(&five_levels, &five_levels.groups[0].options[0]));
        let locked = other(&[("WRP1A_STRT", 7, 0), ("UNLOCK_1A", 1, 0)]);
        assert!(all(&locked).all(|option| !option.changeable));
    }

    fn change(list: &[(&str, u32)]) -> Vec<OptionChange> {
        let one = |(name, value): &(&str, u32)| OptionChange {
            name: (*name).into(),
            value: *value,
        };
        list.iter().map(one).collect()
    }

    fn refusal(word: u32, list: &[(&str, u32)]) -> String {
        plan(&chip(word), &change(list)).unwrap_err().to_string()
    }

    #[test]
    fn never_locks_a_chip_for_ever() {
        for word in [FACTORY, FACTORY & !0xFF00 | 0xBB00] {
            assert!(refusal(word, &[("RDP", 0xCC)]).contains("for ever"));
            assert!(refusal(word, &[("rdp", 0xCC)]).contains("for ever"));
            assert!(refusal(word, &[("BOR_LEV", 0), ("RDP", 0xCC)]).contains("for ever"));
        }
        // No value but these two gets through.
        for value in (0..=0x1FF).filter(|value| ![OPEN, PROTECTED].contains(value)) {
            assert!(plan(&chip(FACTORY), &change(&[("RDP", value)])).is_err());
        }
    }

    #[test]
    fn refuses_what_is_not_known_to_be_reversible() {
        assert!(refusal(FACTORY, &[("SPRMOD", 1)]).contains("reversible"));
        assert!(refusal(FACTORY | 1 << 31, &[("WRP0", 0)]).contains("PCROP"));
        assert!(refusal(FACTORY & !0xFF00 | 0xCC00, &[("BOR_LEV", 0)]).contains("level 2"));
        let mut unknown = chip(FACTORY);
        unknown.incomplete = true;
        let protection = &unknown.groups[0].options[0];
        assert!(!may_change(&unknown, protection), "a lock may be missing");
    }

    #[test]
    fn refuses_mistakes() {
        assert!(refusal(FACTORY, &[("BOR_LEV", 4)]).contains("does not fit"));
        assert!(refusal(FACTORY, &[("BOR", 1)]).contains("no option byte"));
        assert!(refusal(FACTORY, &[("BOR_LEV", 1), ("bor_lev", 2)]).contains("twice"));
        assert!(refusal(FACTORY, &[("BOR_LEV", 3)]).contains("already"));
        assert!(refusal(FACTORY, &[]).contains("already"));
        assert!(refusal(FACTORY, &[("RDP", 0xBB), ("BOR_LEV", 0)]).contains("alone"));
    }

    #[test]
    fn tells_what_happens_and_how_to_go_back() {
        let protect = plan(&chip(FACTORY), &change(&[("RDP", 0xBB)])).unwrap();
        assert!(!protect.erases && protect.back_erases);
        assert_eq!(protect.steps[0].to_meaning.as_deref(), Some("Level 1"));
        let open = plan(&chip(FACTORY & !0xFF00 | 0xBB00), &protect.back).unwrap();
        assert!(open.erases && !open.back_erases);
        let level = plan(&chip(FACTORY), &change(&[("BOR_LEV", 0)])).unwrap();
        assert!(!level.erases && !level.back_erases);
        assert_eq!(level.back, change(&[("BOR_LEV", 3)]));
        let sectors = plan(&chip(FACTORY), &change(&[("WRP0", 0xF5)])).unwrap();
        let meaning = sectors.steps[0].to_meaning.as_deref();
        assert_eq!(meaning, Some("write-protected: 1, 3"));
    }

    #[test]
    fn a_code_belongs_to_one_change_of_one_state() {
        let code = |word, list: &[(&str, u32)]| plan(&chip(word), &change(list)).unwrap().confirm;
        let first = code(FACTORY, &[("BOR_LEV", 0)]);
        assert_eq!(first, code(FACTORY, &[("BOR_LEV", 0)]));
        assert_ne!(first, code(FACTORY, &[("BOR_LEV", 1)]));
        assert_ne!(first, code(FACTORY & !0x20, &[("BOR_LEV", 0)]));
    }

    #[test]
    fn nothing_changes_without_a_yes_to_exactly_this() {
        let of = |word, list: &[(&str, u32)]| plan(&chip(word), &change(list)).unwrap();
        let level = of(FACTORY, &[("BOR_LEV", 0)]);
        let other = of(FACTORY, &[("BOR_LEV", 1)]);
        assert!(check_yes(&level, &level.confirm, false).is_ok());
        assert!(check_yes(&level, "", false).is_err());
        assert!(check_yes(&other, &level.confirm, true).is_err());

        let protected = FACTORY & !0xFF00 | PROTECTED << 8;
        let open = of(protected, &[("RDP", OPEN)]);
        assert!(open.erases);
        assert!(check_yes(&open, &open.confirm, false).is_err());
        assert!(check_yes(&open, &open.confirm, true).is_ok());
    }

    #[test]
    fn looks_whether_only_the_wanted_bits_changed() {
        let now = chip(FACTORY);
        let plan = plan(&now, &change(&[("BOR_LEV", 0), ("WRP0", 0xFD)])).unwrap();
        let wanted = FACTORY & !(0b11 << 2) & !(1 << 17);
        assert!(verify(&now, &plan, &chip(wanted)).is_ok());
        assert!(verify(&now, &plan, &now).is_err());
        let other = chip(wanted & !(1 << 5));
        assert!(verify(&now, &plan, &other).is_err());
    }

    #[test]
    fn nobody_confirms_new_firmware_without_reading_of_it() {
        let quiet = plan(&chip(FACTORY), &change(&[("RDP", 0xBB)])).unwrap();
        let warned = |detail: &str| {
            let mut plan = quiet.clone();
            warn_of_probe(&mut plan, detail.into());
            plan
        };
        let plan = warned("from 2023 to 2026");
        assert_ne!(plan.confirm, quiet.confirm);
        assert_ne!(plan.confirm, warned("from 2024 to 2026").confirm);
        let kinds: Vec<_> = plan.effects.iter().map(|effect| effect.kind).collect();
        assert_eq!(
            kinds,
            [EffectKind::Loss, EffectKind::Warning, EffectKind::Note]
        );
    }
}
