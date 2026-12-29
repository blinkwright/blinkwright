//! What AI assistants learn about Blinkwright, and how they find it.
//!
//! The skill is short and stays the same for a long time, because others
//! publish copies of it. What changes with each version stands in the guides,
//! which are part of the program: they always fit the version that is installed.

pub mod path;
pub mod skill;

/// One topic of `blinkwright guide`, and of the tool `read_guide`.
pub struct Guide {
    pub name: &'static str,
    /// What it helps with, in one line.
    pub about: &'static str,
    pub text: &'static str,
}

macro_rules! guides {
    ($($name:literal: $about:literal,)*) => {
        &[$(Guide {
            name: $name,
            about: $about,
            text: include_str!(concat!("../guides/", $name, ".md")),
        },)*]
    };
}

pub const GUIDES: &[Guide] = guides! {
    "start": "Open or create a project, find out what is missing, build, and write the program",
    "debug": "Breakpoints, steps, live values, registers and memory",
    "crash": "Find out why a program crashed or hangs",
    "text": "Read what the program prints, and answer it: RTT, serial port, breakpoints that print",
    "measure": "Time, interrupts, stack, heap, flash and RAM",
    "zephyr": "Options, devicetree, partitions, tests and updates of a Zephyr project",
    "safety": "What can break hardware or lose data, and what only the user does",
    "mcp": "Connect an assistant over MCP, and what its permission means",
};

pub fn guide(name: &str) -> Result<&'static Guide, String> {
    let found = GUIDES.iter().find(|guide| guide.name == name.trim());
    found.ok_or_else(|| {
        let names: Vec<_> = GUIDES.iter().map(|guide| guide.name).collect();
        format!(
            "there is no guide `{name}`. Choose one of {}",
            names.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_are_short_and_begin_with_a_title() {
        for guide in GUIDES {
            assert!(guide.text.starts_with("# "), "{}", guide.name);
            // More would cost an assistant more than it helps.
            assert!(guide.text.len() < 7000, "{}", guide.name);
        }
        assert!(guide("nothing").err().unwrap().contains("crash"));
    }

    #[test]
    fn the_skill_names_guides_that_exist() {
        let named: Vec<_> = skill::TEXT
            .split("blinkwright guide ")
            .skip(1)
            .filter_map(|text| text.split(|c: char| !c.is_ascii_lowercase()).next())
            .filter(|name| !name.is_empty())
            .collect();
        assert!(named.len() > 3, "{named:?}");
        for name in named {
            guide(name).unwrap();
        }
    }
}
