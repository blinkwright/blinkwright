//! The serial port, which only one program can use at a time.

use api::{Event, OpenSerial, Output, SerialState};

use super::Worker;
use crate::{
    Result,
    build::{Kind, Running},
    device::Device,
    error,
    terminal::{self, Terminal},
};

impl Worker {
    pub(super) fn serial_state(&self) -> SerialState {
        let open = self.terminal.as_ref();
        open.map(|one| one.state.clone()).unwrap_or_default()
    }

    /// Opens the port that somebody asked for, or that of the project.
    pub(super) fn open_wanted_serial(&mut self, wanted: &OpenSerial) -> Result<SerialState> {
        let is_asked = |job: &Running| job.kind == Kind::Device;
        if self.building.as_ref().is_some_and(is_asked) {
            return error("the port is in use while the device is asked or updated");
        }
        if self.writing {
            return error("the port is in use while the program is written");
        }
        let project = self.project()?;
        let port = match wanted.port.as_str() {
            "" => terminal::choose(&project, self.probe_id())?,
            port => port.to_owned(),
        };
        let baud = wanted.baud.unwrap_or(project.debug.baud);
        let format = wanted.format.clone().unwrap_or(project.debug.format);
        self.load_program();
        self.open_serial(port, baud, format, wanted.reset)
    }

    pub(super) fn open_again(&mut self, open: SerialState, reset: bool) -> Result<SerialState> {
        match open.port {
            Some(port) => self.open_serial(port, open.baud, open.format, reset),
            None => Ok(open),
        }
    }

    pub(super) fn open_serial(
        &mut self,
        port: String,
        baud: u32,
        format: String,
        reset: bool,
    ) -> Result<SerialState> {
        self.terminal = None;
        self.terminals += 1;
        let sender = self.sender.clone();
        let opened = Terminal::open(self.terminals, port, baud, format, reset, sender);
        let state = opened.as_ref().map_or_else(
            |error| SerialState {
                problem: error.to_string(),
                ..SerialState::default()
            },
            |terminal| terminal.state.clone(),
        );
        self.terminal = opened.ok();
        self.tell(&Event::Serial(state.clone()));
        if self.terminal.is_none() {
            return error(state.problem);
        }
        Ok(state)
    }

    /// Takes the serial port away from all clients, because only one program can
    /// use it. [`Self::give_port_back`] opens it again.
    pub(super) fn device(&mut self, port: String, baud: Option<u32>) -> Result<Device> {
        if self.building.is_some() || self.writing {
            return error(self.wait_before("asking the device"));
        }
        // It leaves the serial port alone.
        if port.starts_with(bluetooth::PREFIX) {
            return Ok(Device { port, baud: 0 });
        }
        let project = self.project()?;
        let open = self.terminal.as_ref().map(|t| t.state.clone());
        let port = match (port.as_str(), &open) {
            ("", Some(open)) if open.port.is_some() => open.port.clone().unwrap_or_default(),
            ("", _) => terminal::choose(&project, self.probe_id())?,
            _ => port,
        };
        let same = open.filter(|open| open.port.as_ref() == Some(&port));
        let usual = same.as_ref().map(|open| open.baud);
        if same.is_some() {
            self.reopen = same;
            self.close_serial();
        }
        Ok(Device {
            baud: baud.or(usual).unwrap_or(project.debug.baud),
            port,
        })
    }

    pub(super) fn give_port_back(&mut self) {
        if let Some(open) = self.reopen.take()
            && let Err(error) = self.open_again(open, false)
        {
            self.output(format!("{error}\n"));
        }
    }

    pub(super) fn port_to_reopen(&self) -> Option<String> {
        self.reopen.as_ref().and_then(|open| open.port.clone())
    }

    pub(super) fn close_serial(&mut self) {
        if self.terminal.take().is_some() {
            self.tell(&Event::Serial(SerialState::default()));
        }
    }

    pub(super) fn received(&mut self, id: u64, data: std::result::Result<Vec<u8>, String>) {
        let Some(terminal) = self.terminal.as_mut().filter(|t| t.id == id) else {
            return;
        };
        match data {
            Ok(data) => {
                let text = terminal.receive(&data, &self.program, &self.folder);
                self.tell(&Event::Received(Output { text }));
            }
            Err(problem) => {
                self.terminal = None;
                self.tell(&Event::Serial(SerialState {
                    problem: format!("The serial port is lost: {problem}"),
                    ..SerialState::default()
                }));
            }
        }
    }

    pub(super) fn terminal(&mut self) -> Result<&mut Terminal> {
        match &mut self.terminal {
            Some(terminal) => Ok(terminal),
            None => error("no serial port is open"),
        }
    }
}
