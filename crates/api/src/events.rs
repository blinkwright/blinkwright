//! What the engine tells without being asked, and the types of its state.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{BuildReport, Halt, Interface, Location, Slots, Variable};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum Event {
    /// Number of streaming events skipped for this slow connection.
    Dropped(u64),
    State(State),
    /// The connection to the chip ended, and nobody asked for it: why, and what
    /// to do. The state follows.
    Lost(String),
    Breakpoints(Vec<Breakpoint>),
    Watchpoints(Vec<WatchpointStatus>),
    /// Nothing without a chip.
    Slots(Option<Slots>),
    /// Texts of breakpoints that print instead of stopping.
    Messages(Vec<Printed>),
    Samples(Samples),
    /// Text from the program.
    Log(Log),
    /// Text from the compiler and from the engine itself.
    Output(Output),
    /// Another client builds the project. Who builds gets a reply instead.
    Building,
    /// The build of another client has ended.
    Built(BuildReport),
    /// A client did something to the chip.
    Action(Action),
    /// The serial port was opened, closed or lost.
    Serial(SerialState),
    /// Text from the serial port. Lines that begin with `---` explain
    /// addresses in the line before.
    Received(Output),
    /// How far the update of a device is.
    Updating(UpdateProgress),
    /// The engine has ended or the connection is lost. Made by the client.
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProgress {
    pub step: UpdateStep,
    /// Of the program that is sent.
    pub percent: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStep {
    /// Reads what the device has.
    Comparing,
    Sending,
    /// Tells the bootloader about the new program.
    Preparing,
    /// The bootloader installs the new program, which can take a minute.
    Restarting,
    /// Tells the bootloader not to go back.
    Keeping,
}

/// A client of the engine. The number tells two with the same name apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub client: u64,
    /// Such as `the window` or `Claude Code`.
    pub name: String,
}

/// Something that a client did to the chip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    /// Seconds since 1970.
    pub time: i64,
    pub by: Actor,
    /// Comes after the name, for example `halted the program`.
    pub what: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SerialState {
    /// The open port.
    pub port: Option<String>,
    pub baud: u32,
    /// Data bits, parity and stop bits, such as `8N1`.
    #[serde(default)]
    pub format: String,
    /// Why the port was lost.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    /// Of the code of the engine and its drivers, if it was built from Git.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub project: String,
    pub folder: PathBuf,
    pub chip: String,
    pub program: Option<PathBuf>,
    /// Set while a chip is connected.
    pub connection: Option<Connection>,
    pub state: State,
    /// The project is being built, by whoever started it.
    #[serde(default)]
    pub building: bool,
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
    /// The operating system with threads in the program, such as `FreeRTOS`.
    #[serde(default)]
    pub system: Option<String>,
    /// Whether the program has a heap that can be shown.
    #[serde(default)]
    pub heap: bool,
    /// Whether the probe and the chip can use the SWO pin.
    #[serde(default)]
    pub swo: bool,
    /// A file with the state of a chip, in which nothing can run.
    #[serde(default)]
    pub saved: bool,
    /// How many cores are debugged together.
    #[serde(default = "one")]
    pub cores: u32,
}

fn one() -> u32 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    #[default]
    Disconnected,
    /// Connecting or writing the program.
    Busy {
        action: String,
        /// Debugging follows. Otherwise the program is only written, or the
        /// chip erased.
        #[serde(default)]
        debugs: bool,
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
    /// The core that is shown, if several are debugged together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core: Option<u32>,
    /// Why a fault happened, or what a watched variable did, in words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explanation: Vec<String>,
    /// Which function of the stack to look at first. The function, the address
    /// and the line here are its. After a crash it is the one that crashed, and
    /// the handler is before it.
    #[serde(default, skip_serializing_if = "is_innermost")]
    pub frame: usize,
    /// The crash came from a write some instructions before this line. `reset`
    /// with `exact` lets the next one stop at its own line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inexact: bool,
    /// Who halted, stepped or started the program. Missing if it stopped by
    /// itself, such as at a breakpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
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

/// What happens when the program comes to a breakpoint or watchpoint. Without
/// any content it always stops.
///
/// The core stands still for a moment while a rule is checked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// Only when this is true, for example `motor.duty > 0.9`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub condition: String,
    /// Passes so many times before it does something.
    #[serde(skip_serializing_if = "is_zero")]
    pub skip: u32,
    /// Prints this and goes on, for example `speed {motor.speed_rpm}`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
}

fn is_innermost(frame: &usize) -> bool {
    *frame == 0
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

impl Rule {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What a user asks for at a line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineBreakpoint {
    pub line: u32,
    #[serde(flatten)]
    pub rule: Rule,
}

impl From<u32> for LineBreakpoint {
    fn from(line: u32) -> Self {
        Self {
            line,
            rule: Rule::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub file: PathBuf,
    /// Where the user wants it.
    pub line: u32,
    #[serde(flatten)]
    pub rule: Rule,
    /// How many times the program was here since its start, with a true
    /// condition.
    #[serde(default)]
    pub hits: u32,
    pub state: BreakpointState,
}

/// Which accesses to a variable count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Writing another value.
    #[default]
    Change,
    Write,
    Read,
    /// Reading and writing.
    Any,
}

/// Stops the program when it uses a variable.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Watchpoint {
    /// A variable or an address that stays at one place.
    pub expression: String,
    #[serde(default)]
    pub access: Access,
    #[serde(flatten)]
    pub rule: Rule,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WatchpointStatus {
    #[serde(flatten)]
    pub watchpoint: Watchpoint,
    #[serde(default)]
    pub hits: u32,
    pub state: BreakpointState,
}

/// A text from a breakpoint with a message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Printed {
    /// Seconds since the connection.
    pub time: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BreakpointState {
    /// Nothing is known before the program is built.
    Waiting,
    /// Set, or ready to be set when a chip is connected. The line can be a
    /// later one than the user wanted. It is 0 for variables.
    Ready { line: u32 },
    /// There is no code at this line.
    NoCode,
    /// The chip has no free unit for it.
    NoSlot { limit: usize },
    /// The condition, the message or the variable has a mistake.
    Wrong { why: String },
}

/// An active function.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub function: String,
    pub address: u32,
    pub location: Option<Location>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Assembly {
    /// `None` for code that belongs to no known function.
    pub function: Option<String>,
    pub instructions: Vec<Instruction>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instruction {
    pub address: u32,
    /// The bytes, as the disassembler groups them.
    pub code: String,
    pub name: String,
    pub arguments: String,
    /// Where a jump or call goes.
    pub target: Option<u32>,
    pub location: Option<Location>,
    /// The text of the source line, at the first instruction of it.
    pub source: Option<String>,
}

/// The stack of `main` and of the interrupts. It grows down from `top`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StackUse {
    /// Whose stack it is, if the program has threads.
    #[serde(default)]
    pub thread: Option<String>,
    pub top: u32,
    pub limit: u32,
    /// What lies below the limit, such as variables.
    pub below: String,
    /// Bytes in use. Unknown while the program runs.
    pub used: Option<u32>,
    /// The stack has left its place.
    pub overflow: bool,
    /// The most bytes in use since the measurement began.
    pub highest: Option<u32>,
}

/// Where the bytes of a search are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Matches {
    pub found: Vec<u32>,
    /// The first address that cannot be read, if the search came that far. It
    /// saw nothing behind it.
    pub end: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    /// Number of bytes.
    pub compared: u32,
    pub differences: Vec<Difference>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub address: u32,
    pub length: u32,
    /// The first bytes, in the file or program.
    #[serde(with = "crate::hex")]
    pub wanted: Vec<u8>,
    /// The same on the chip.
    #[serde(with = "crate::hex")]
    pub found: Vec<u8>,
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
