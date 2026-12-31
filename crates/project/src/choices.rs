//! What the command line and an assistant change in the project file.

use std::{io, path::Path};

use serde::Deserialize;

use crate::{Interface, Project, suggest_chip};

/// What is missing here stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Choices {
    pub chip: Option<String>,
    /// Zephyr's name of the board.
    pub board: Option<String>,
    pub probe: Option<String>,
    pub interface: Option<Interface>,
    pub speed_khz: Option<u32>,
    /// The serial port of the board.
    pub port: Option<String>,
    pub baud: Option<u32>,
    pub format: Option<String>,
    /// The ELF file that the build makes.
    pub program: Option<String>,
    /// Not for assistants: it would be a shell for one that has none.
    #[serde(skip)]
    pub build: Option<String>,
}

impl Choices {
    /// Writes them into the project file, and makes one if there is none.
    pub fn save(self, folder: &Path) -> io::Result<Project> {
        self.check()
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, why))?;
        let mut project = Project::load(folder)?;
        let set = |place: &mut String, new: Option<String>| {
            if let Some(new) = new {
                *place = new;
            }
        };
        set(&mut project.target.board, self.board);
        set(&mut project.target.chip, self.chip);
        if !project.has_target() {
            project.target.chip = suggest_chip(folder).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the files of this project do not name a chip. Choose it with --chip, or `chip` over MCP",
                )
            })?;
        }
        let debug = &mut project.debug;
        set(&mut debug.probe, self.probe);
        set(&mut debug.port, self.port);
        set(&mut debug.format, self.format);
        debug.interface = self.interface.unwrap_or(debug.interface);
        debug.speed_khz = self.speed_khz.unwrap_or(debug.speed_khz);
        debug.baud = self.baud.unwrap_or(debug.baud);
        set(&mut project.build.program, self.program);
        set(&mut project.build.command, self.build);
        project.save(folder)?;
        Ok(project)
    }

    /// Otherwise the mistake shows only when the port is opened.
    fn check(&self) -> Result<(), String> {
        if self.baud == Some(0) {
            return Err("0 is no speed of a serial port. The usual one is 115200".into());
        }
        if let Some(format) = &self.format {
            format.parse::<serial::Format>()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs};

    use super::*;

    #[test]
    fn changes_only_what_is_chosen() {
        let folder = env::temp_dir().join(format!("blinkwright-choices-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let nothing = Choices::default().save(&folder).unwrap_err();
        assert!(nothing.to_string().contains("--chip"), "{nothing}");

        let text = "[target]\nchip = \"STM32F407VG\"\n\n[debug]\n# The left one.\nbaud = 9600\n";
        fs::write(folder.join(crate::FILE_NAME), text).unwrap();
        let choices = Choices {
            port: Some("/dev/cu.usbmodem1".into()),
            build: Some("make".into()),
            ..Choices::default()
        };
        let project = choices.save(&folder).unwrap();
        assert_eq!(project, Project::load(&folder).unwrap());
        assert_eq!(project.target.chip, "STM32F407VG");
        assert_eq!(
            (project.debug.baud, &*project.build.command),
            (9600, "make")
        );
        let text = fs::read_to_string(folder.join(crate::FILE_NAME)).unwrap();
        assert!(text.contains("# The left one."), "{text}");
        fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn a_wrong_serial_port_changes_nothing() {
        let name = format!("blinkwright-wrong-choices-{}", std::process::id());
        let folder = env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        let good = Choices {
            chip: Some("STM32F407VG".into()),
            baud: Some(9600),
            format: Some("7E1".into()),
            ..Choices::default()
        };
        good.clone().save(&folder).unwrap();
        let file = folder.join(crate::FILE_NAME);
        let before = fs::read_to_string(&file).unwrap();
        for (wrong, expected) in [
            (
                Choices {
                    baud: Some(0),
                    ..good.clone()
                },
                "115200",
            ),
            (
                Choices {
                    format: Some("9X9".into()),
                    ..good
                },
                "8N1",
            ),
        ] {
            let why = wrong.save(&folder).unwrap_err().to_string();
            assert!(why.contains(expected), "{why}");
        }
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn an_assistant_cannot_choose_the_build_command() {
        let wrong = serde_json::from_str::<Choices>(r#"{ "build": "rm" }"#);
        assert!(wrong.unwrap_err().to_string().contains("build"));
    }
}
