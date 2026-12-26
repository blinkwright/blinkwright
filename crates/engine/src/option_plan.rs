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
const LOCKED: u32 = 0xCC;
/// The STM32F4, whose option bytes ST describes in the same way for all chips.
const FAMILY: [u16; 10] = [
    0x413, 0x419, 0x421, 0x423, 0x431, 0x433, 0x434, 0x441, 0x458, 0x463,
];
const REVERSIBLE: [&str; 4] = ["BOR_LEV", "WDG_SW", "nRST_STOP", "nRST_STDBY"];
const WRITE_PROTECTION: [&str; 3] = ["WRP0", "nWRP0", "nWRP12"];

pub(crate) fn is_known(device_id: u16) -> bool {
    FAMILY.contains(&device_id)
}

/// Whether an option of this chip may be changed at all.
pub(crate) fn may_change(device_id: u16, name: &str) -> bool {
    is_known(device_id)
        && (name == READ_PROTECTION
            || REVERSIBLE.contains(&name)
            || WRITE_PROTECTION.contains(&name))
}

/// Values that nobody shall even be offered.
pub(crate) fn is_for_ever(name: &str, value: u32) -> bool {
    name == READ_PROTECTION && value == LOCKED
}

pub(crate) fn plan(now: &OptionBytes, wanted: &[OptionChange]) -> Result<OptionPlan> {
    if now.incomplete {
        return error("not all option bytes of this chip are known, so none can be changed");
    }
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
            steps.push(step(option, change.value));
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
        effects: effects(&steps),
        erases: target == Some(OPEN),
        // A chip that was protected does not get its program back.
        back: back.collect(),
        back_erases: target == Some(PROTECTED),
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
            OPEN | PROTECTED => Ok(()),
            LOCKED => error(
                "0xCC is protection level 2. It locks the chip for ever, so Blinkwright never \
                 sets it",
            ),
            _ => error("use 0xAA for no protection, or 0xBB for level 1"),
        };
    }
    // With PCROP the same bits mean the opposite, and there is no simple way back.
    let has_pcrop = self::value(now, "SPRMOD").is_some_and(|mode| mode != 0);
    if WRITE_PROTECTION.contains(&name.as_str()) && has_pcrop {
        return error("PCROP is active, so the write protection stays as it is");
    }
    Ok(())
}

fn step(option: &OptionByte, to: u32) -> OptionStep {
    let named = option.choices.iter().find(|choice| choice.value == to);
    OptionStep {
        name: option.name.clone(),
        width: option.width,
        from: option.value,
        to,
        from_meaning: option.meaning.clone(),
        to_meaning: named
            .map(|choice| choice.meaning.clone())
            .or_else(|| protected_parts(option, to)),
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
fn effects(steps: &[OptionStep]) -> Vec<OptionEffect> {
    use EffectKind::{Loss, Note, Warning};
    let mut list = Vec::new();
    for step in steps {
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
            ("WDG_SW", 0) => (
                Warning,
                "The watchdog runs from the start",
                "A program that does not serve it is reset again and again.",
            ),
            (name, to) if WRITE_PROTECTION.contains(&name) && to & step.from != step.from => (
                Warning,
                "Protected sectors cannot be programmed",
                "Not until the protection is removed again.",
            ),
            ("BOR_LEV", _) => (
                Warning,
                "Check the supply voltage",
                "Below the new level the chip stays in reset.",
            ),
            _ => continue,
        });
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

/// The words to write: their address, what the chip has, and that with the new
/// bits.
pub(crate) fn words(
    now: &OptionBytes,
    plan: &OptionPlan,
    mut read: impl FnMut(u32) -> Result<u32>,
) -> Result<Vec<(u32, u32, u32)>> {
    let mut words: Vec<(u32, u32, u32)> = Vec::new();
    for step in &plan.steps {
        let option = find(now, &step.name)?;
        let index = match words.iter().position(|word| word.0 == option.address) {
            Some(index) => index,
            None => {
                let word = read(option.address)?;
                words.push((option.address, word, word));
                words.len() - 1
            }
        };
        let mask = u32::MAX >> (32 - option.width) << option.bit;
        let word = &mut words[index].2;
        // The chip can have changed since it was read.
        if (*word & mask) >> option.bit != step.from {
            return error("the option bytes have changed in the meantime. Look at them again");
        }
        *word = *word & !mask | step.to << option.bit;
    }
    Ok(words)
}

/// Compares all option bytes, also those that should have stayed.
pub(crate) fn verify(before: &OptionBytes, plan: &OptionPlan, after: &OptionBytes) -> Result<()> {
    let old = before.groups.iter().flat_map(|group| &group.options);
    for option in old {
        let step = plan.steps.iter().find(|step| step.name == option.name);
        let wanted = step.map_or(option.value, |step| step.to);
        let found = value(after, &option.name);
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
            choices: vec![OptionChoice {
                value: 0xBB,
                meaning: "Level 1".into(),
            }],
            changeable: may_change(0x433, name),
        };
        OptionBytes {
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
        }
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
        assert!(!may_change(0x450, "RDP"), "other families");
        assert!(!may_change(0x433, "SPRMOD"));
        let mut unknown = chip(FACTORY);
        unknown.incomplete = true;
        assert!(plan(&unknown, &change(&[("BOR_LEV", 0)])).is_err());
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
    fn changes_only_the_wanted_bits() {
        let now = chip(FACTORY);
        let plan = plan(&now, &change(&[("BOR_LEV", 0), ("WRP0", 0xFD)])).unwrap();
        let new = words(&now, &plan, |_| Ok(FACTORY)).unwrap();
        let wanted = FACTORY & !(0b11 << 2) & !(1 << 17);
        assert_eq!(new, [(0x4002_3C14, FACTORY, wanted)]);
        assert!(words(&now, &plan, |_| Ok(FACTORY & !(1 << 2))).is_err());
        assert!(verify(&now, &plan, &chip(wanted)).is_ok());
        assert!(verify(&now, &plan, &now).is_err());
        let other = chip(wanted & !(1 << 5));
        assert!(verify(&now, &plan, &other).is_err());
    }
}
