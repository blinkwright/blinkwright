//! Turns `hardware.toml` into a page that shows what was tested on real boards.

use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    fs,
    path::Path,
};

use serde::Deserialize;

const HEAD: &str = "\
<!-- Written by `cargo xtask hardware` from hardware.toml. Do not edit. -->
# Tests on real boards

The automated tests use an emulated chip. Only these tests show that a function works with a real \
probe and a real chip.

## Make a test

1. Connect the board as the table below says, and open the folder of a project that runs on it.
2. Choose the chip and the probe in `blinkwright.toml` or in the window, and build.
3. Run the test. It **replaces the program on the chip**, and needs half a minute:

   ```bash
   blinkwright test-board
   ```

4. Keep the result, with a name from the table and the name printed on the board:

   ```bash
   blinkwright test-board --record path/to/blinkwright/hardware.toml --setup stm32-jlink --board \"NUCLEO-F401RE\"
   ```

5. Do the tests by hand, and add their names to `passed` or `failed` of the new entry.
6. Run `cargo xtask hardware` to write this page again.

Without `--record`, the exit code tells whether a check failed, for automated tests.
";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    setup: Vec<Setup>,
    check: Vec<Check>,
    #[serde(default)]
    waiting: Vec<Waiting>,
    #[serde(default)]
    result: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    id: String,
    chips: String,
    probe: String,
    wiring: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    id: String,
    by: By,
    name: String,
}

/// A board that nobody has tested yet.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Waiting {
    board: String,
    setup: String,
    brings: String,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum By {
    Command,
    Hand,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    setup: String,
    board: String,
    date: String,
    version: String,
    computer: String,
    chip: String,
    probe: String,
    speed_khz: u32,
    voltage_mv: Option<u32>,
    passed: Vec<String>,
    #[serde(default)]
    failed: BTreeMap<String, String>,
    #[serde(default)]
    skipped: BTreeMap<String, String>,
}

impl Entry {
    fn sign(&self, check: &str) -> &'static str {
        if self.failed.contains_key(check) {
            "✗"
        } else if self.passed.iter().any(|one| one == check) {
            "●"
        } else if self.skipped.contains_key(check) {
            "–"
        } else {
            ""
        }
    }
}

pub fn write(root: &Path) -> Result<String, String> {
    let path = root.join("hardware.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let registry = Registry::parse(&text)?;
    let page = root.join("docs/hardware.md");
    fs::write(&page, registry.page()).map_err(|e| format!("{}: {e}", page.display()))?;
    Ok(format!(
        "{} results for {} setups",
        registry.result.len(),
        registry.setup.len()
    ))
}

impl Registry {
    fn parse(text: &str) -> Result<Self, String> {
        let registry: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        let setups: HashSet<_> = registry.setup.iter().map(|one| &one.id).collect();
        let checks: HashSet<_> = registry.check.iter().map(|one| &one.id).collect();
        if setups.len() != registry.setup.len() || checks.len() != registry.check.len() {
            return Err("an id is used twice".into());
        }
        for one in &registry.waiting {
            if !setups.contains(&one.setup) {
                return Err(format!("there is no setup `{}`", one.setup));
            }
        }
        for entry in &registry.result {
            if !setups.contains(&entry.setup) {
                return Err(format!("there is no setup `{}`", entry.setup));
            }
            let names = entry.passed.iter().chain(entry.failed.keys());
            for name in names.chain(entry.skipped.keys()) {
                if !checks.contains(name) {
                    return Err(format!("there is no check `{name}`"));
                }
            }
        }
        Ok(registry)
    }

    fn page(&self) -> String {
        let mut page = HEAD.to_owned();
        page.push_str("\n## What to test together\n\n");
        page.push_str("| Name | Chips | Probe | Wiring | Newest result |\n");
        page.push_str("| --- | --- | --- | --- | --- |\n");
        for setup in &self.setup {
            let results = self.result.iter().filter(|one| one.setup == setup.id);
            let newest = results.max_by(|a, b| a.date.cmp(&b.date));
            let newest = newest.map_or("Not tested yet".into(), |one| {
                let state = match one.failed.len() {
                    0 => "● all passed".into(),
                    failed => format!("✗ {failed} failed"),
                };
                format!("{state}, {}", one.date)
            });
            let Setup {
                id,
                chips,
                probe,
                wiring,
            } = setup;
            writeln!(page, "| `{id}` | {chips} | {probe} | {wiring} | {newest} |").unwrap();
        }
        let is_tested = |board: &str| self.result.iter().any(|one| one.board == board);
        let mut waiting = self.waiting.iter().filter(|one| !is_tested(&one.board));
        if let Some(first) = waiting.next() {
            page.push_str("\n## Boards that wait for their first test\n\n");
            page.push_str("| Board | Name | What it would show |\n| --- | --- | --- |\n");
            for one in std::iter::once(first).chain(waiting) {
                let (board, setup, brings) = (&one.board, &one.setup, &one.brings);
                writeln!(page, "| {board} | `{setup}` | {brings} |").unwrap();
            }
        }
        for (by, title) in [
            (By::Command, "Checks of `blinkwright test-board`"),
            (By::Hand, "Checks by hand"),
        ] {
            write!(page, "\n## {title}\n\n| Name | What |\n| --- | --- |\n").unwrap();
            for check in self.check.iter().filter(|check| check.by == by) {
                writeln!(page, "| `{}` | {} |", check.id, check.name).unwrap();
            }
        }
        if let Some(open) = self.never_by_hand() {
            writeln!(page, "\nNo result has these yet: {open}.").unwrap();
        }
        page.push_str("\n## Results\n");
        if self.result.is_empty() {
            page.push_str("\nNo real board was tested yet.\n");
            return page;
        }
        page.push_str("\n● passed, ✗ failed, – not possible with this chip, probe or program\n");
        for entry in self.result.iter().rev() {
            self.entry(entry, &mut page);
        }
        page
    }

    /// "All passed" in the table is only about the checks of the command.
    fn never_by_hand(&self) -> Option<String> {
        let has = |id: &String| {
            let mut results = self.result.iter();
            results.any(|one| one.passed.contains(id) || one.failed.contains_key(id))
        };
        let open = self.check.iter().filter(|check| check.by == By::Hand);
        let open = open.filter(|check| !has(&check.id));
        let names: Vec<_> = open.map(|check| format!("`{}`", check.id)).collect();
        (!names.is_empty()).then(|| names.join(", "))
    }

    fn entry(&self, entry: &Entry, page: &mut String) {
        let voltage = entry.voltage_mv.map(|mv| format!(", {mv} mV"));
        write!(
            page,
            "\n### {}, {}\n\n`{}` · {} · {} at {} kHz{} · version {} · {}\n\n",
            entry.board,
            entry.date,
            entry.setup,
            entry.chip,
            entry.probe,
            entry.speed_khz,
            voltage.unwrap_or_default(),
            entry.version,
            entry.computer
        )
        .unwrap();
        let signs = self.check.iter().filter_map(|check| {
            let sign = entry.sign(&check.id);
            (!sign.is_empty()).then(|| format!("{sign} {}", check.id))
        });
        page.push_str(&signs.collect::<Vec<_>>().join(" · "));
        page.push('\n');
        if !entry.failed.is_empty() {
            page.push('\n');
        }
        for (name, why) in &entry.failed {
            writeln!(page, "- `{name}`: {why}").unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESULT: &str = r#"
        [[result]]
        setup = "stm32-jlink"
        board = "NUCLEO"
        date = "2027-01-02"
        version = "1"
        computer = "macos"
        chip = "STM32F401RE"
        probe = "J-Link"
        speed_khz = 4000
        passed = ["program"]
        [result.failed]
        swo = "nothing was received"
    "#;

    #[test]
    fn the_page_is_up_to_date() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let text = fs::read_to_string(root.join("hardware.toml")).unwrap();
        let page = fs::read_to_string(root.join("docs/hardware.md")).unwrap();
        let wanted = Registry::parse(&text).unwrap().page();
        assert!(
            page.replace("\r\n", "\n") == wanted,
            "run `cargo xtask hardware`"
        );
    }

    #[test]
    fn shows_results() {
        let text = include_str!("../../hardware.toml");
        let text = text.split("\n[[result]]").next().unwrap().to_owned() + RESULT;
        let page = Registry::parse(&text).unwrap().page();
        assert!(page.contains("✗ 1 failed, 2027-01-02"));
        assert!(page.contains("● program · ✗ swo"));
        assert!(page.contains("- `swo`: nothing was received"));
        let wrong = text.replace("[\"program\"]", "[\"dance\"]");
        assert_eq!(
            Registry::parse(&wrong).err().unwrap(),
            "there is no check `dance`"
        );
    }
}
