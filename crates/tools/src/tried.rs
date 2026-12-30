//! Which versions of the programs of others Blinkwright was tried with. Another
//! one mostly works, so nothing is refused. But who has trouble must learn that
//! nobody has tried this version yet.

use crate::Tool;

const LIST: &str = include_str!("../data/tried.txt");

/// Espressif's version, which comes with ESP-IDF.
pub const OPENOCD: &str = "OpenOCD";
pub const STLINK_V2: &str = "ST-LINK/V2 firmware";
pub const STLINK_V3: &str = "STLINK-V3 firmware";

/// Programs and firmware with the versions that were tried, oldest first.
pub fn tried() -> impl Iterator<Item = (&'static str, Vec<&'static str>)> {
    let lines = LIST.lines().filter(|line| !line.starts_with('#'));
    lines.filter_map(|line| {
        let (name, versions) = line.split_once(':')?;
        Some((name, versions.split_whitespace().collect()))
    })
}

/// What the user should know about this version, to stand below or behind its
/// name. Nothing if it was tried, or if Blinkwright keeps no list of this
/// program.
pub fn untried(name: &str, version: &str) -> Option<String> {
    let (_, tried) = tried().find(|(own, _)| *own == name)?;
    let (oldest, newest) = (tried.first()?, tried.last()?);
    let own = numbers(version);
    if own.is_empty() || tried.iter().any(|one| numbers(one) == own) {
        return None;
    }
    let others = if own > numbers(newest) {
        format!("only versions up to {newest}")
    } else if own < numbers(oldest) {
        format!("only versions from {oldest} on")
    } else {
        format!("only others such as {newest}")
    };
    let advice = match name {
        // Nobody can go back to an older one.
        STLINK_V2 | STLINK_V3 => "please report it".to_owned(),
        _ => format!("try {newest}"),
    };
    Some(format!(
        "Not tried with Blinkwright yet, {others}. If something does not work, {advice}"
    ))
}

/// The same for a tool that `version` was asked about.
pub fn untried_tool(tool: Tool, version: Option<&str>) -> Option<String> {
    untried(tool.name(), version?)
}

/// `10.16a` comes after `10.16`, and `v0.12.0-esp32-20261216` after the same
/// name with an earlier date.
fn numbers(version: &str) -> Vec<u32> {
    let parts = version.split(|c: char| !c.is_ascii_digit());
    let mut numbers: Vec<u32> = parts.filter_map(|part| part.parse().ok()).collect();
    if !numbers.is_empty() {
        let letter = version.chars().last().filter(char::is_ascii_lowercase);
        numbers.extend(letter.map(u32::from));
    }
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_only_something_about_versions_that_nobody_tried() {
        let of = |version| untried("J-Link Software", version);
        assert_eq!(of("10.16"), None);
        let newer = of("10.16a").unwrap();
        assert!(newer.contains("up to 10.16."), "{newer}");
        assert!(of("8.10a").unwrap().contains("from 10.14 on"));
        assert!(of("10.15").unwrap().contains("such as 10.16"));
        assert_eq!(of("no number"), None);
        assert_eq!(untried("CMake", "4.0"), None);
        let openocd = |date: &str| untried(OPENOCD, &format!("v0.12.0-esp32-{date}"));
        assert_eq!(openocd("20260831"), None);
        assert!(openocd("20991216").unwrap().contains("up to v0.12.0"));
        assert!(openocd("20240318").unwrap().contains("from v0.12.0"));
        // Its firmware cannot be exchanged for an older one.
        assert!(untried(STLINK_V2, "J99").unwrap().contains("report it"));
    }

    #[test]
    fn each_line_names_something_that_is_asked_for() {
        let tools: Vec<_> = Tool::ALL.iter().map(|tool| tool.name()).collect();
        for (name, versions) in tried() {
            let is_other = [OPENOCD, STLINK_V2, STLINK_V3].contains(&name);
            assert!(is_other || tools.contains(&name), "{name}");
            assert!(!versions.is_empty(), "{name}");
            let is_sorted = versions.is_sorted_by_key(|version| numbers(version));
            assert!(is_sorted, "{name}: the oldest comes first");
        }
    }
}
