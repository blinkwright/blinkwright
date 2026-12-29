//! The serial port of the board: text from the program, with the places in the
//! source for addresses in it.

use std::{path::Path, sync::mpsc::SyncSender};

use api::{PortEntry, SerialState};
use project::Project;
use serial::{Port, PortInfo};
use symbols::Program;

use crate::{Error, Result, error, server::Incoming};

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

pub(crate) fn list() -> Result<Vec<PortEntry>> {
    let entry = |port: PortInfo| PortEntry {
        id: port.id,
        name: port.name,
    };
    Ok(serial::list()?.into_iter().map(entry).collect())
}

/// The port that the project wants. Never guesses between several, but knows
/// the one of the board that `probe` is on.
pub(crate) fn choose(project: &Project, probe: Option<&str>) -> Result<String> {
    if !matches!(project.debug.port.as_str(), "" | "auto") {
        return Ok(project.debug.port.clone());
    }
    let esp = project::esp_target(&project.target.chip).is_some();
    let ports = serial::list()?;
    let probe = probe.unwrap_or(&project.debug.probe);
    match same_device(&ports, probe) {
        Some(port) => Ok(port.id.clone()),
        None => pick(&ports, esp),
    }
}

/// The only port of the USB device that is also the probe `kind:serial`.
fn same_device<'a>(ports: &'a [PortInfo], probe: &str) -> Option<&'a PortInfo> {
    // A J-Link's port has zeros before its number.
    let plain = |number: &str| number.trim_start_matches('0').to_uppercase();
    let wanted = plain(probe.split_once(':')?.1);
    let mut found = ports.iter().filter(|port| {
        let number = port.serial_number.as_deref();
        !wanted.is_empty() && number.is_some_and(|number| plain(number) == wanted)
    });
    found.next().filter(|_| found.next().is_none())
}

fn pick(ports: &[PortInfo], esp: bool) -> Result<String> {
    let usb: Vec<_> = ports.iter().filter(|port| port.usb).collect();
    let likely: Vec<_> = usb.iter().copied().filter(|port| port.esp && esp).collect();
    match (likely.as_slice(), usb.as_slice()) {
        ([port], _) | ([], [port]) => Ok(port.id.clone()),
        ([], []) => error("no serial port on USB is connected"),
        _ => {
            let names: Vec<_> = usb.iter().map(|port| port.id.as_str()).collect();
            error(format!(
                "several serial ports are connected: {}. Name one, or choose it in the project settings",
                names.join(", ")
            ))
        }
    }
}

/// An open port and what has arrived of the last line.
pub(crate) struct Terminal {
    /// Text of an older port can still be on its way.
    pub id: u64,
    pub state: SerialState,
    port: Port,
    /// The beginning of a character that is not complete.
    rest: Vec<u8>,
    line: String,
}

impl Terminal {
    pub fn open(
        id: u64,
        name: String,
        baud: u32,
        format: String,
        reset: bool,
        worker: SyncSender<Incoming>,
    ) -> Result<Self> {
        let bits = format.parse().map_err(Error)?;
        let port = Port::open_as(&name, baud, bits, move |data| {
            let data = data.map(<[u8]>::to_vec).map_err(|e| e.to_string());
            worker.send(Incoming::Received(id, data)).ok();
        });
        let mut port = port.map_err(|e| {
            let refused = e.kind() == std::io::ErrorKind::PermissionDenied;
            let reason = if cfg!(target_os = "linux") && refused {
                probe::LINUX_RIGHTS.into()
            } else {
                e.to_string()
            };
            Error(format!("cannot open the port {name}: {reason}"))
        })?;
        if reset {
            port.reset_esp()?;
        }
        Ok(Self {
            id,
            state: SerialState {
                port: Some(name),
                baud,
                format,
                problem: String::new(),
            },
            port,
            rest: Vec::new(),
            line: String::new(),
        })
    }

    pub fn send(&mut self, text: &str) -> Result<()> {
        Ok(self.port.send(text.as_bytes())?)
    }

    pub fn reset(&mut self) -> Result<()> {
        Ok(self.port.reset_esp()?)
    }

    /// Makes text of what has arrived. After each line with addresses of the
    /// program, for example of a crash, come lines with their places.
    pub fn receive(&mut self, data: &[u8], program: &Program, folder: &Path) -> String {
        const LONGEST_LINE: usize = 4096;
        self.rest.extend_from_slice(data);
        let mut text = String::new();
        for part in take_text(&mut self.rest).split_inclusive('\n') {
            text.push_str(part);
            self.line.push_str(part);
            if part.ends_with('\n') {
                for place in places(&self.line, program, folder) {
                    text.push_str(&format!("--- {place}\n"));
                }
            }
            if part.ends_with('\n') || self.line.len() > LONGEST_LINE {
                self.line.clear();
            }
        }
        text
    }
}

/// Takes all complete characters. Others become a replacement character.
fn take_text(bytes: &mut Vec<u8>) -> String {
    let incomplete = match std::str::from_utf8(bytes) {
        Err(error) if error.error_len().is_none() => bytes.split_off(error.valid_up_to()),
        Err(error) => {
            // Something wrong comes first. Look again behind it.
            let wrong = error.valid_up_to() + error.error_len().unwrap_or(1);
            let mut behind = bytes.split_off(wrong);
            let before = String::from_utf8_lossy(bytes).into_owned();
            let text = before + &take_text(&mut behind);
            *bytes = behind;
            return text;
        }
        Ok(_) => Vec::new(),
    };
    let text = String::from_utf8_lossy(bytes).into_owned();
    *bytes = incomplete;
    text
}

/// Describes the addresses of functions in a line.
fn places(line: &str, program: &Program, folder: &Path) -> Vec<String> {
    const MOST: usize = 64;
    let mut places = Vec::new();
    for (start, _) in line.match_indices("0x") {
        let Some(number) = line.get(start + 2..start + 10) else {
            continue;
        };
        let Ok(address) = u32::from_str_radix(number, 16) else {
            continue;
        };
        let Some(name) = program.function_name(address) else {
            continue;
        };
        let mut place = format!("0x{number}: {name}");
        if let Some(at) = program.location(address) {
            let file = at.file.strip_prefix(folder).unwrap_or(&at.file);
            place.push_str(&format!(" at {}:{}", file.display(), at.line));
        }
        if !places.contains(&place) && places.len() < MOST {
            places.push(place);
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_complete_characters() {
        let mut bytes = "caff\u{e8}".as_bytes()[..5].to_vec();
        assert_eq!(take_text(&mut bytes), "caff");
        bytes.push(0xA8);
        assert_eq!(take_text(&mut bytes), "\u{e8}");
        let mut bytes = b"a\xFFb\xC3".to_vec();
        assert_eq!(take_text(&mut bytes), "a\u{FFFD}b");
        assert_eq!(bytes, [0xC3]);
    }

    #[test]
    fn knows_the_port_of_the_probe() {
        let port = |id: &str, number: &str| PortInfo {
            id: id.into(),
            name: id.into(),
            usb: true,
            esp: false,
            serial_number: Some(number.into()),
        };
        let mut ports = vec![port("a", "000682802224"), port("b", "066eff34")];
        let id = |ports: &[PortInfo], probe| same_device(ports, probe).map(|p| p.id.clone());
        assert_eq!(id(&ports, "jlink:682802224").as_deref(), Some("a"));
        assert_eq!(id(&ports, "stlink:066EFF34").as_deref(), Some("b"));
        assert_eq!(id(&ports, "stlink:0"), None);
        assert_eq!(id(&ports, "emulator"), None);
        // Some probes have two ports.
        ports.push(port("c", "000682802224"));
        assert_eq!(id(&ports, "jlink:682802224"), None);
    }

    #[test]
    fn never_guesses_between_ports() {
        let port = |id: &str, usb, esp| PortInfo {
            id: id.into(),
            name: id.into(),
            usb,
            esp,
            serial_number: None,
        };
        let mut ports = vec![port("bluetooth", false, false), port("a", true, true)];
        assert_eq!(pick(&ports, false).unwrap(), "a");
        ports.push(port("b", true, false));
        assert_eq!(pick(&ports, true).unwrap(), "a");
        assert!(pick(&ports, false).is_err());
        ports.push(port("c", true, true));
        assert!(pick(&ports, true).is_err());
        assert!(pick(&ports[..1], true).is_err());
    }
}
