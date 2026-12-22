//! Historical results from the reviewed registry shipped with this build.
use api::{CheckOutcome, HardwareEvidence, RecordedCheck};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Registry {
    #[serde(default)]
    result: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    setup: String,
    board: String,
    chip: String,
    date: String,
    version: String,
    computer: String,
    probe: String,
    speed_khz: u32,
    passed: Vec<String>,
    #[serde(default)]
    failed: BTreeMap<String, String>,
    #[serde(default)]
    skipped: BTreeMap<String, String>,
}

impl Entry {
    fn evidence(&self) -> HardwareEvidence {
        let names: BTreeSet<_> = self
            .passed
            .iter()
            .chain(self.failed.keys())
            .chain(self.skipped.keys())
            .collect();
        let mut flash = Vec::new();
        let mut debug = Vec::new();
        let mut other = Vec::new();
        for id in names {
            let (outcome, reason) = if let Some(reason) = self.failed.get(id) {
                (CheckOutcome::Failed, Some(reason.clone()))
            } else if self.passed.contains(id) {
                (CheckOutcome::Passed, None)
            } else {
                (CheckOutcome::Skipped, self.skipped.get(id).cloned())
            };
            let check = RecordedCheck {
                id: id.clone(),
                outcome,
                reason,
            };
            match id.as_str() {
                "program" | "verify" => flash.push(check),
                "registers" | "memory" | "step" | "stack" | "breakpoint" | "live"
                | "live-memory" | "watchpoint" | "halt" | "threads" | "peripherals" | "swo"
                | "restart" | "fault" | "reset" | "attach" => debug.push(check),
                _ => other.push(check),
            }
        }
        HardwareEvidence {
            setup: self.setup.clone(),
            board: self.board.clone(),
            date: self.date.clone(),
            version: self.version.clone(),
            computer: self.computer.clone(),
            probe: self.probe.clone(),
            speed_khz: self.speed_khz,
            flash,
            debug,
            other,
        }
    }
}

pub(super) fn records(text: &str) -> Result<Vec<(String, HardwareEvidence)>, toml::de::Error> {
    let registry: Registry = toml::from_str(text)?;
    Ok(registry
        .result
        .into_iter()
        .map(|entry| {
            let evidence = entry.evidence();
            (entry.chip, evidence)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_failures_skips_and_missing_checks() {
        let records = records(
            r#"
[[result]]
setup = "test"
board = "Example"
chip = "STM32TEST01"
date = "2026-12-19"
version = "0.0.1+8"
computer = "macos aarch64"
probe = "J-Link, SEGGER library 10.14"
speed_khz = 4000
passed = ["program", "verify", "step", "serial"]
[result.failed]
verify = "readback differs"
[result.skipped]
threads = "no RTOS"
"#,
        )
        .unwrap();
        let (chip, evidence) = &records[0];
        assert_eq!(chip, "STM32TEST01");
        assert_eq!(evidence.flash.len(), 2);
        assert_eq!(evidence.flash[0].outcome, CheckOutcome::Passed);
        assert_eq!(evidence.flash[1].outcome, CheckOutcome::Failed);
        assert_eq!(
            evidence.flash[1].reason.as_deref(),
            Some("readback differs")
        );
        assert_eq!(evidence.debug.len(), 2);
        assert_eq!(evidence.debug[1].outcome, CheckOutcome::Skipped);
        assert_eq!(evidence.other[0].id, "serial");
    }

    #[test]
    fn reads_the_bundled_reviewed_registry() {
        let records = records(include_str!("../../../../hardware.toml")).unwrap();
        let (_, evidence) = records
            .iter()
            .find(|(chip, _)| chip == "STM32F401RE")
            .unwrap();
        assert!(!evidence.flash.is_empty());
        assert!(!evidence.debug.is_empty());
    }
}
