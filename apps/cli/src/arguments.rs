//! What can be written after `blinkwright`.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(name = "blinkwright", version, about = "Builds and debugs firmware")]
pub struct Arguments {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    pub json: bool,
    /// Folder of the project. Found from the current folder otherwise
    #[arg(long, short = 'C', global = true, value_name = "FOLDER")]
    pub project: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Write the project file: which chip, and how to reach it
    Init {
        /// For example STM32F407VG. Found in the project files otherwise
        #[arg(long)]
        chip: Option<String>,
        /// `auto`, `emulator`, `jlink`, `stlink` or an entry of `probes`
        #[arg(long)]
        probe: Option<String>,
        #[arg(long)]
        interface: Option<Interface>,
        #[arg(long, value_name = "KHZ")]
        speed: Option<u32>,
    },
    /// Check which programs are installed
    Doctor,
    /// List the connected debug probes
    Probes,
    /// List the chips whose name contains a text
    Chips { text: Option<String> },

    /// Build the project
    Build,
    /// Build, write the program to the chip and stop at `main`
    Debug {
        /// Write the program that is there already
        #[arg(long)]
        no_build: bool,
    },
    /// Connect to the chip without disturbing its program
    Attach,
    /// Give the chip back. Its program continues
    Detach,
    /// Show what the chip does
    Status,

    /// Let the program run
    Run {
        /// Wait until it stops again
        #[arg(long)]
        wait: bool,
    },
    /// Stop the program
    Halt,
    /// Run to the next line
    Step {
        #[arg(default_value = "over")]
        kind: StepKind,
    },
    /// Run to a line, for example `src/main.c:42`
    RunTo { place: String },
    /// Start the program again
    Reset {
        /// Wait before the first instruction
        #[arg(long)]
        halt: bool,
    },

    /// Breakpoints
    #[command(subcommand)]
    Break(Break),

    /// Show the active functions
    Stack,
    /// Show the local variables
    Locals {
        /// Number from `stack`
        #[arg(long, default_value_t = 0)]
        frame: usize,
        #[arg(long, default_value = "automatic")]
        format: Format,
    },
    /// Read expressions such as `motor.pid[2].gain`
    Get {
        #[arg(required = true)]
        expressions: Vec<String>,
        #[arg(long, default_value_t = 0)]
        frame: usize,
        #[arg(long, default_value = "automatic")]
        format: Format,
    },
    /// Change a variable, or a register such as `$r0`
    Set {
        expression: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Follow variables while the program runs, as CSV
    Watch {
        #[arg(required = true)]
        expressions: Vec<String>,
        /// Samples per second
        #[arg(long, default_value_t = 10)]
        rate: u32,
        /// End after this time
        #[arg(long)]
        seconds: Option<f64>,
    },
    /// Show the core registers
    Registers,
    /// Read or write memory of any kind
    #[command(subcommand)]
    Memory(MemoryCommand),
    /// Registers of peripherals, with their names
    #[command(subcommand)]
    Peripheral(PeripheralCommand),
    /// Show the text that the program sends over RTT
    Log {
        /// End after this time
        #[arg(long)]
        seconds: Option<f64>,
    },
}

#[derive(Subcommand)]
pub enum Break {
    /// For example `src/main.c:42`
    Add {
        #[arg(required = true)]
        places: Vec<String>,
    },
    Remove {
        #[arg(required = true)]
        places: Vec<String>,
    },
    List,
    /// Remove all
    Clear,
}

#[derive(Subcommand)]
pub enum MemoryCommand {
    Read {
        /// A number or an expression, for example 0x20000000 or `&motor`
        address: String,
        #[arg(default_value_t = 64)]
        length: u32,
        /// Write the bytes to a file
        #[arg(long)]
        output: Option<PathBuf>,
    },
    Write {
        address: String,
        /// Hexadecimal bytes, for example 01A0
        data: String,
    },
}

#[derive(Subcommand)]
pub enum PeripheralCommand {
    /// List the peripherals of the chip
    List,
    /// Read `GPIOA`, or one register such as `GPIOA.ODR` with its fields
    Read { path: String },
    /// Change a register or a field, for example `GPIOA.ODR.ODR5` to 1
    Write { path: String, value: String },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Interface {
    Swd,
    Jtag,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum StepKind {
    Over,
    Into,
    Out,
    Instruction,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Format {
    Automatic,
    Hex,
    Binary,
}

impl From<StepKind> for api::StepKind {
    fn from(kind: StepKind) -> Self {
        match kind {
            StepKind::Over => Self::Over,
            StepKind::Into => Self::Into,
            StepKind::Out => Self::Out,
            StepKind::Instruction => Self::Instruction,
        }
    }
}

impl From<Format> for api::Format {
    fn from(format: Format) -> Self {
        match format {
            Format::Automatic => Self::Automatic,
            Format::Hex => Self::Hex,
            Format::Binary => Self::Binary,
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::Arguments;

    #[test]
    fn commands_are_consistent() {
        Arguments::command().debug_assert();
    }
}
