//! Which rules of MISRA C a project wants. A rule counts unless the project
//! switches it off. The project first has to want MISRA C at all.

use std::path::Path;

use project::{Analysis, Project};
use serde::Serialize;

use super::{
    hints::HINTS,
    misra::{EDITIONS, RENUMBERED},
};

/// In MISRA C:2025, this rule counts only for who asks for it.
const DISAPPLIED: &str = "15.5";
/// Not in MISRA C:2025, or with another number.
const OLD: [&str; 5] = ["1.2", "11.7", "17.6", "21.1", "21.2"];
const NEW: [&str; 4] = ["5.10", "8.18", "8.19", "20.15"];
pub const PROFILES: [&str; 2] = ["essential", "all"];
/// Our own choice of rules whose violations are nearly always mistakes. The
/// others are mostly about the style that MISRA wants.
const ESSENTIAL: [&str; 38] = [
    "1.3", "3.1", "7.1", "8.3", "8.6", "9.1", "9.4", "12.2", "12.4", "12.5", "13.2", "13.6",
    "14.1", "14.3", "16.3", "17.3", "17.4", "17.5", "18.1", "18.2", "18.3", "18.6", "19.1", "20.6",
    "21.13", "21.14", "21.17", "21.18", "21.19", "21.20", "22.1", "22.2", "22.3", "22.4", "22.5",
    "22.6", "22.7", "20.14",
];
pub(super) const OFF: &str = "MISRA C is off in this project. Switch it on in Settings → Code \
    analysis, or with `blinkwright misra --check on`.";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MisraRule {
    pub number: &'static str,
    /// In our own words. MISRA owns the texts of the rules.
    pub about: &'static str,
    pub on: bool,
}

/// The rules of the edition that can be checked, in order.
pub fn misra_rules(wanted: &Analysis) -> Vec<MisraRule> {
    let is_newest = wanted.misra == "2025";
    let absent: &[&str] = if is_newest { &OLD } else { &NEW };
    let known = HINTS.iter().filter(|(number, _)| !absent.contains(number));
    let mut rules: Vec<_> = known
        .map(|(number, about)| MisraRule {
            number,
            about,
            on: is_on(wanted, number),
        })
        .collect();
    rules.sort_by_key(|rule| {
        let mut parts = rule.number.split('.').map(|part| part.parse().unwrap_or(0));
        (parts.next().unwrap_or(0u32), parts.next().unwrap_or(0u32))
    });
    rules
}

fn is_on_at_first(wanted: &Analysis, number: &str) -> bool {
    match wanted.misra_profile.as_str() {
        "essential" => ESSENTIAL.contains(&number),
        _ => !(wanted.misra == "2025" && number == DISAPPLIED),
    }
}

/// Begins again with the rules of this profile.
pub fn choose_misra_profile(wanted: &mut Analysis, profile: &str) {
    wanted.misra_profile = profile.to_owned();
    wanted.misra_on.clear();
    wanted.misra_off.clear();
}

pub(super) fn is_on(wanted: &Analysis, number: &str) -> bool {
    let has = |list: &[String]| list.iter().any(|rule| rule == number);
    has(&wanted.misra_on) || (is_on_at_first(wanted, number) && !has(&wanted.misra_off))
}

pub fn switch_misra_rule(wanted: &mut Analysis, number: &str, on: bool) {
    wanted.misra_on.retain(|rule| rule != number);
    wanted.misra_off.retain(|rule| rule != number);
    if on == is_on_at_first(wanted, number) {
        return;
    }
    let list = if on {
        &mut wanted.misra_on
    } else {
        &mut wanted.misra_off
    };
    list.push(number.to_owned());
}

/// What to change in the choice of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MisraChange {
    pub check: Option<bool>,
    pub profile: Option<String>,
    pub edition: Option<String>,
    pub on: Vec<String>,
    pub off: Vec<String>,
}

/// Changes the choice of a project. Nothing is saved if a rule is unknown.
pub fn choose_misra(folder: &Path, change: &MisraChange) -> Result<Analysis, String> {
    let mut project = Project::load(folder).map_err(|error| error.to_string())?;
    let wanted = &mut project.analysis;
    if *change == MisraChange::default() {
        return Ok(project.analysis);
    }
    if let Some(check) = change.check {
        wanted.switch_misra(check);
    }
    let (on, off) = (&change.on, &change.off);
    let chooses = change.profile.is_some() || change.edition.is_some();
    if !wanted.wants_misra() && (chooses || !on.is_empty() || !off.is_empty()) {
        return Err(OFF.into());
    }
    if let Some(profile) = &change.profile {
        if !PROFILES.contains(&profile.as_str()) {
            return Err("Use the profile essential or all.".into());
        }
        choose_misra_profile(wanted, profile);
    }
    if let Some(edition) = &change.edition {
        wanted.misra.clone_from(edition);
    }
    check_edition(&wanted.misra)?;
    let known = misra_rules(wanted);
    for (list, on) in [(on, true), (off, false)] {
        for rule in list {
            let rule = newest(rule, &wanted.misra);
            if !known.iter().any(|known| known.number == rule) {
                return Err(format!(
                    "Rule {rule} of MISRA C:{} is not checked. `blinkwright misra` lists those \
                     that are.",
                    wanted.misra
                ));
            }
            switch_misra_rule(wanted, rule, on);
        }
    }
    let wanted = project.analysis.clone();
    project.save(folder).map_err(|error| error.to_string())?;
    Ok(wanted)
}

pub(super) fn check_edition(edition: &str) -> Result<(), String> {
    if EDITIONS.contains(&edition) {
        return Ok(());
    }
    Err(format!(
        "MISRA C:{edition} is not known. Set `misra` under `[analysis]` in blinkwright.toml to \
         2012, 2023 or 2025."
    ))
}

/// The number that a rule has in this edition.
pub(super) fn newest<'a>(number: &'a str, edition: &str) -> &'a str {
    let new = RENUMBERED.iter().find(|(old, _)| *old == number);
    let new = new.filter(|_| edition == "2025");
    new.map_or(number, |(_, new)| new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_is_on_unless_the_project_switches_it_off() {
        let mut wanted = Analysis::default();
        let numbers: Vec<_> = misra_rules(&wanted).iter().map(|r| r.number).collect();
        assert_eq!(numbers.len(), 157);
        assert!(numbers.contains(&"20.15") && !numbers.contains(&"21.1"));
        assert!(!is_on(&wanted, "15.5") && is_on(&wanted, "7.1"));
        switch_misra_rule(&mut wanted, "15.5", true);
        switch_misra_rule(&mut wanted, "7.1", false);
        assert!(is_on(&wanted, "15.5") && !is_on(&wanted, "7.1"));
        switch_misra_rule(&mut wanted, "15.5", false);
        switch_misra_rule(&mut wanted, "7.1", true);
        assert_eq!(wanted, Analysis::default());
        for edition in ["2012", "2023"] {
            wanted.misra = edition.into();
            assert_eq!(misra_rules(&wanted).len(), 158);
            assert!(is_on(&wanted, "15.5"));
        }
        assert_eq!(newest("21.2", "2025"), "5.10");
        assert_eq!(newest("21.2", "2012"), "21.2");
    }

    #[test]
    fn the_essential_rules_exist_and_begin_a_new_choice() {
        let mut wanted = Analysis::default();
        assert!(!wanted.wants_misra(), "nobody has to have it");
        wanted.switch_misra(true);
        assert!(wanted.wants_misra());
        let on = |wanted: &Analysis| misra_rules(wanted).iter().filter(|r| r.on).count();
        assert_eq!(on(&wanted), ESSENTIAL.len());
        switch_misra_rule(&mut wanted, "15.1", true);
        switch_misra_rule(&mut wanted, "9.1", false);
        assert!(is_on(&wanted, "15.1") && !is_on(&wanted, "9.1"));
        // Off and on again keeps what was chosen.
        wanted.switch_misra(false);
        assert!(!wanted.wants_misra());
        wanted.switch_misra(true);
        assert!(is_on(&wanted, "15.1") && !is_on(&wanted, "9.1"));
        choose_misra_profile(&mut wanted, "all");
        assert_eq!(on(&wanted), 156);

        // Projects that chose rules before this switch existed keep them.
        let old = Analysis {
            misra_off: vec!["8.7".into()],
            ..Analysis::default()
        };
        assert!(old.wants_misra() && on(&old) == 155);
    }
}
