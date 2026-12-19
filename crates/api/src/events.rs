//! What the engine tells without being asked, and the types of its state.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Halt, Interface, Location, Variable};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum Event {
    State(State),
    Breakpoints(Vec<Breakpoint>),
    Samples(Samples),
    /// Text from the program.
    Log(Log),
    /// Text from the compiler and from the engine itself.
    Output(Output),
    /// The engine has ended or the connection is lost. Made by the client.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub project: String,
    pub folder: PathBuf,
    pub chip: String,
    pub program: Option<PathBuf>,
    /// Set while a chip is connected.
    pub connection: Option<Connection>,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub probe: String,
    /// Name and version of the probe.
    pub description: String,
    pub interface: Interface,
    pub speed_khz: u32,
    pub voltage_mv: Option<u32>,
    /// What the chip says about itself.
    pub core: String,
    pub device: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    #[default]
    Disconnected,
    /// Connecting or writing the program.
    Busy {
        action: String,
    },
    Running,
    Halted(Stop),
}

impl State {
    pub fn is_halted(&self) -> bool {
        matches!(self, Self::Halted(_))
    }

    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Running | Self::Halted(_))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub reason: Reason,
    pub address: u32,
    pub function: Option<String>,
    pub location: Option<Location>,
    /// Why a fault happened, in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explanation: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Request,
    Breakpoint,
    Watchpoint,
    Fault,
    Step,
    /// At the start of the program or of `main`.
    Start,
}

impl From<Halt> for Reason {
    fn from(halt: Halt) -> Self {
        match halt {
            Halt::Request => Self::Request,
            Halt::Breakpoint => Self::Breakpoint,
            Halt::Watchpoint => Self::Watchpoint,
            Halt::Fault => Self::Fault,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub file: PathBuf,
    /// Where the user wants it.
    pub line: u32,
    pub state: BreakpointState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BreakpointState {
    /// Nothing is known before the program is built.
    Waiting,
    /// Set, or ready to be set when a chip is connected. The line can be a
    /// later one than the user wanted.
    Ready { line: u32 },
    /// There is no code at this line.
    NoCode,
    /// The chip has no free breakpoint for it.
    NoSlot { limit: usize },
}

/// An active function.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub function: String,
    pub address: u32,
    pub location: Option<Location>,
}

/// Values of watched variables, several points in time at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Samples {
    /// Samples per second that the probe really reaches.
    pub rate: f32,
    pub points: Vec<Sample>,
    /// The newest values as text, in the order of the request.
    pub values: Vec<Watched>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Seconds since the connection.
    pub time: f64,
    pub values: Vec<Option<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Watched {
    Value(Variable),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Log {
    pub channel: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub text: String,
}

/// An error or warning of the compiler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub error: bool,
    pub file: PathBuf,
    pub line: u32,
    pub column: u32,
    pub message: String,
}
