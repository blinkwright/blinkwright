//! Everything that a client can ask for.

use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Access, Action, Assembly, Breakpoint, Cell, Comparison, Failure, Format, Frame, LineBreakpoint,
    Location, Matches, Problem, Request, SerialState, StackUse, State, Static, Status, Variable,
    Watchpoint, WatchpointStatus, hex,
};

/// Defines the requests, and [`Call`], which is any of them.
macro_rules! requests {
    ($($(#[$about:meta])* $method:literal $name:ident {
        $($(#[$field_about:meta])* $field:ident: $type:ty,)*
    } -> $reply:ty;)*) => {
        $($(#[$about])*
        #[derive(Clone, Debug, Serialize, Deserialize)]
        pub struct $name { $($(#[$field_about])* pub $field: $type,)* }

        impl Request for $name {
            const METHOD: &'static str = $method;
            type Reply = $reply;
        })*

        #[derive(Clone, Debug)]
        pub enum Call { $($name($name),)* }

        impl Call {
            pub const METHODS: &'static [&'static str] = &[$($method),*];

            pub fn parse(method: &str, params: Option<Value>) -> Result<Self, Failure> {
                let params = params.unwrap_or_else(|| Value::Object(Default::default()));
                let wrong = |error: serde_json::Error| Failure {
                    code: Failure::WRONG_PARAMETERS,
                    message: format!("{method}: {error}"),
                };
                match method {
                    $($method => serde_json::from_value(params).map(Self::$name).map_err(wrong),)*
                    _ => Err(Failure {
                        code: Failure::UNKNOWN_METHOD,
                        message: format!("there is no request `{method}`"),
                    }),
                }
            }
        }
    };
}

/// Replies without content.
pub type Done = ();

requests! {
    /// Independent of project validity, connected targets and build artifacts.
    "protocol" GetProtocol {} -> String;

    /// What the engine is doing.
    "status" GetStatus {} -> Status;

    /// Tells the other clients who this one is. The reply is its number in
    /// [`Actor`]. The breakpoints of a client that `takes_breakpoints` go when
    /// it leaves. Those of others stay, because a command ends at once.
    "introduce" Introduce { name: String, takes_breakpoints: bool, } -> u64;

    /// What the clients did to the chip lately, oldest first.
    "actions" ListActions {} -> Vec<Action>;

    /// Ends the engine. Other clients lose their connection too.
    "shutdown" Shutdown {} -> Done;

    /// Ends the engine for another version of Blinkwright, but only if nobody
    /// needs it. The reply is what it still does, or nothing. Assistants stay
    /// connected all day, so they do not count.
    "shutdown.idle" EndIfIdle {
        /// Only answer, and go on.
        only_ask: bool,
    } -> Option<String>;

    /// The probes that are connected to this computer.
    "probes" ListProbes {} -> Vec<ProbeEntry>;

    /// Names of all chips that the installed software knows.
    "chips" ListChips {} -> Vec<ChipEntry>;

    "build.profiles" ListBuildProfiles {} -> Vec<BuildProfile>;

    /// A new build of a Zephyr project beside the others. Does not choose it.
    "build.profile.add" AddBuildProfile { name: String, board: String, kind: ProfileKind, } -> Done;
    /// Answers with its files that were changed, and so stay.
    "build.profile.remove" RemoveBuildProfile { name: String, } -> Vec<String>;
    "build.profile" SelectBuildProfile { name: String, program: String, } -> Done;

    /// What the last build of a Zephyr project made: its program, a bootloader
    /// and those for other cores.
    "build.images" ListImages {} -> Vec<ProgramImage>;
    /// Makes a key of its own for the updates of a Zephyr project, and signs
    /// with it from the next build on. Never replaces one. Answers with its file.
    "build.key" CreateSigningKey {} -> String;

    /// Builds the project. The output arrives as events, the reply at the end.
    "build" RunBuild {} -> BuildReport;

    /// Looks for a few seconds which devices are near over Bluetooth. The first
    /// time, macOS asks the user whether this is allowed.
    "device.nearby" ListBluetooth {} -> Vec<BluetoothDevice>;
    /// Whether the options of the project let updates come over Bluetooth.
    "device.ways" GetUpdateWays {} -> UpdateWays;
    /// The programs that a running device has, asked with MCUmgr over its serial
    /// port or over Bluetooth. The port is that of the project, or the only one
    /// on USB.
    "device.images" ListDeviceImages {
        #[serde(default)]
        port: String,
        #[serde(default)]
        baud: Option<u32>,
        /// Also tells the bootloader to keep the one that runs.
        #[serde(default)]
        keep: bool,
    } -> Vec<DeviceImage>;
    /// Adds what a Zephyr project needs to take updates to its options: the
    /// bootloader MCUboot, and MCUmgr over the serial port. Answers with the
    /// files that changed, or none if all was there.
    "device.prepare" TakeUpdates {
        /// Over Bluetooth instead, for a program that uses it already.
        #[serde(default)]
        bluetooth: bool,
    } -> Vec<String>;
    /// Lets the radio and all interrupts go on at a breakpoint, or not. Adds the
    /// options that a Zephyr project needs for it, or removes them. Answers with
    /// the files that changed. It holds from the next build and session on.
    "debug.radio" KeepRadio { on: bool, } -> Vec<String>;
    /// Sends the update of the last build to a running device, starts it and
    /// looks whether it runs. How far it is arrives as events. [`CancelBuild`]
    /// stops it.
    "device.update" UpdateDevice {
        #[serde(default)]
        port: String,
        #[serde(default)]
        baud: Option<u32>,
        /// Another file, seen from the project.
        #[serde(default)]
        file: String,
        /// Only until the next restart. Then the old program is back.
        #[serde(default)]
        on_trial: bool,
    } -> DeviceUpdate;

    /// The tests of a Zephyr project, and the board that would run them.
    "tests" ListTests {} -> ProjectTests;
    /// Writes a small test that passes, to begin with. Never replaces a file.
    /// Answers with its source, seen from the project.
    "tests.create" CreateTest {} -> String;
    /// Builds and runs tests with Zephyr's program Twister. The output arrives
    /// as events, the reply at the end. [`CancelBuild`] stops it, and so does
    /// the end of this client.
    "tests.run" RunTests {
        /// Their names, or all without this.
        #[serde(default)]
        tests: Vec<String>,
        /// The one of the project without this, or an emulated one instead.
        #[serde(default)]
        board: String,
        /// On the board that is connected. Each test replaces its program.
        #[serde(default)]
        device: bool,
        /// The serial port of the device. That of the project without this.
        #[serde(default)]
        port: String,
    } -> TestReport;

    /// Request cancellation of compilation, tests or the update of a device. Never stops a flash operation.
    "build.cancel" CancelBuild {
        /// Limit automatic cancellation to the client that started the job.
        #[serde(default)]
        own_only: bool,
    } -> Done;

    /// The boards that Zephyr knows, for the project file.
    "boards" ListBoards {} -> Vec<BoardEntry>;

    /// Writes the program to the chip and starts it, without debugging. The
    /// output of other tools arrives as events, the reply at the end.
    "program" WriteProgram {} -> Done;

    /// Erases the whole flash of an STM32, a Nordic chip or an ESP32 and ends
    /// debugging. The option bytes of an STM32 stay, the settings of a Nordic
    /// chip do not. It also opens an STM32 or a Nordic chip that is locked.
    "erase" EraseChip {
        /// The name of the chip, from somebody who knows what is lost.
        confirm: String,
    } -> Done;

    /// The options of a Zephyr or ESP-IDF project, as they would be with these
    /// changes. Saves nothing.
    "config.read" ReadConfig {
        #[serde(default)]
        changes: Vec<ConfigChange>,
        /// Also finds options that cannot be used yet, and tells why.
        #[serde(default)]
        search: String,
    } -> Config;

    /// Saves the changes in the file of the project. The next build uses them.
    "config.save" SaveConfig { changes: Vec<ConfigChange>, } -> Config;

    /// All options that can be written into `prj.conf`, also those that need
    /// others first.
    "config.known" ListOptions {} -> Vec<KnownOption>;

    /// What a file of the devicetree can name. Gives the properties for the
    /// devices of the board and for `compatible`.
    "devices.known" ListKnownDevices {
        #[serde(default)]
        compatible: Vec<String>,
    } -> KnownDevices;

    /// What is wrong in the options and overlays of a Zephyr project, as the
    /// files are saved now. The build would tell the same, but later.
    "zephyr.check" CheckZephyr {} -> Vec<Problem>;

    /// The devicetree of a Zephyr project, as it would be with these changes.
    /// Saves nothing.
    "devices.read" ReadDevices {
        #[serde(default)]
        additions: Vec<NewDevice>,
        #[serde(default)]
        changes: Vec<DeviceChange>,
    } -> DeviceTree;

    /// Saves the changes in an overlay of the project. The next build uses them.
    "devices.save" SaveDevices {
        #[serde(default)]
        additions: Vec<NewDevice>,
        #[serde(default)]
        changes: Vec<DeviceChange>,
    } -> DeviceTree;

    /// The partitions of the flash of a Zephyr project, as they would be with
    /// these changes. Saves nothing.
    "partitions.read" ReadPartitions {
        #[serde(default)]
        changes: Vec<PartitionChange>,
    } -> Partitions;

    /// Saves the changes in an overlay of the project, and in the one of its
    /// bootloader. The next build uses them.
    "partitions.save" SavePartitions { changes: Vec<PartitionChange>, } -> Partitions;

    /// Sensors, memories and others that Zephyr has a driver for and that sit
    /// on I2C or SPI, by words.
    "devices.find" FindParts { search: String, } -> Vec<Part>;

    /// ST's loaders for a flash memory beside the chip of the project.
    "flash.loaders" ListFlashLoaders {} -> Vec<LoaderEntry>;

    /// The serial ports of this computer.
    "ports" ListPorts {} -> Vec<PortEntry>;

    "serial" GetSerial {} -> SerialState;

    /// Opens a serial port for all clients.
    "serial.open" OpenSerial {
        /// The one of the project without this.
        #[serde(default)]
        port: String,
        #[serde(default)]
        baud: Option<u32>,
        /// Such as `7E1`. The one of the project without this.
        #[serde(default)]
        format: Option<String>,
        /// Starts the program of an ESP32 again, to see its first lines.
        #[serde(default)]
        reset: bool,
    } -> SerialState;

    "serial.close" CloseSerial {} -> Done;

    "serial.send" SendSerial { text: String, } -> Done;

    /// Resets an ESP32 through its serial port.
    "serial.reset" ResetSerial {} -> Done;

    /// Connects to the chip as the project file says.
    "connect" Connect {
        /// Writes the program to the chip and starts it from the beginning.
        /// Otherwise the running program is not disturbed.
        #[serde(default)]
        program: bool,
    } -> Status;

    /// Gives the chip back. The program continues.
    "disconnect" Disconnect {} -> Done;

    /// Writes the registers, the memory, the peripherals and the program of a
    /// halted chip to a file, to look at them later without the chip.
    "state.save" SaveState { file: PathBuf, } -> Done;

    /// Opens such a file in place of a chip. Nothing in it can run or change.
    "state.open" OpenState { file: PathBuf, } -> Status;

    "run" Run {} -> State;

    "halt" Pause {} -> State;

    /// Starts a step. The `state` event tells when and where it ends.
    "step" Step { kind: StepKind, } -> State;

    /// Runs to a line, as if a breakpoint were there once.
    "run_to" RunTo { file: PathBuf, line: u32, } -> State;

    /// Starts the program again.
    "reset" Reset {
        /// Waits before the first instruction.
        #[serde(default)]
        halt: bool,
        /// Until the next reset, each write ends before the next instruction
        /// begins, so that a crash names the exact line. The program runs a
        /// little slower. Only a Cortex-M3 or M4 can do it.
        #[serde(default)]
        exact: bool,
    } -> State;

    /// Replaces all breakpoints of a file.
    "breakpoints.set" SetBreakpoints {
        file: PathBuf,
        lines: Vec<LineBreakpoint>,
    } -> Vec<Breakpoint>;

    "breakpoints" ListBreakpoints {} -> Vec<Breakpoint>;

    /// Replaces all variables that stop the program when it uses them.
    "watchpoints.set" SetWatchpoints { watchpoints: Vec<Watchpoint>, } -> Vec<WatchpointStatus>;

    "watchpoints" ListWatchpoints {} -> Vec<WatchpointStatus>;

    /// How many places the connected chip has for breakpoints, and how many
    /// are taken.
    "breakpoints.slots" GetSlots {} -> Option<Slots>;

    /// The instructions of the function at a place: its name, an address, an
    /// expression, or nothing for where the program stands. Functions also
    /// work without a chip.
    "assembly" GetAssembly {
        #[serde(default)]
        place: String,
    } -> Assembly;

    /// How much of the stack is used now, and at most since `stack.measure`.
    "stack.use" GetStackUse {
        /// Leaves out the highest use, which takes a moment with a slow probe.
        #[serde(default)]
        quick: bool,
    } -> StackUse;

    /// Fills the free part of the stack with a pattern, to see later how much
    /// was used. The core must be halted.
    "stack.measure" MeasureStack {} -> StackUse;

    /// Where these bytes are.
    "memory.find" FindMemory {
        /// Stop as soon as the first match is known, as for Find next.
        #[serde(default)]
        first_only: bool,
        address: String,
        length: u32,
        #[serde(with = "hex")]
        data: Vec<u8>,
    } -> Matches;

    /// Writes the same bytes again and again.
    "memory.fill" FillMemory {
        address: String,
        length: u32,
        #[serde(with = "hex")]
        data: Vec<u8>,
    } -> Done;

    /// Writes memory to a file, byte by byte.
    "memory.save" SaveMemory { address: String, length: u32, file: PathBuf, } -> Done;

    /// Compares the memory from an address with such a file, or the flash with
    /// the compiled program.
    "memory.compare" CompareMemory {
        #[serde(default)]
        address: String,
        #[serde(default)]
        file: Option<PathBuf>,
    } -> Comparison;

    /// Finds out from which sources the program on the chip was built. Compares
    /// the flash with the builds that this computer remembers.
    "identify" IdentifyProgram {} -> ProgramOrigin;

    /// From now on, refuses to read memory for this client where reading would
    /// change something, such as the data register of a UART. A register that
    /// the client names in `ReadPeripheral` is still read.
    "careful" BeCareful {} -> Done;

    /// The active functions, innermost first. The core must be halted.
    "stack" GetStack {} -> Vec<Frame>;

    /// Receives the SWO pin: text of the program, and where the time goes.
    /// Begins to count anew if it is on already.
    "timing.start" StartTiming {} -> ();

    "timing.stop" StopTiming {} -> ();

    /// Records each access to up to four variables of at most 4 bytes, over the
    /// SWO pin. `timing.stop` ends it, and `timing.start` too.
    "accesses.start" StartAccesses {
        expressions: Vec<String>,
        /// To write another value is recorded like any writing.
        #[serde(default)]
        access: Access,
    } -> ();

    /// The last accesses since the start, the oldest one first. Also possible
    /// after the end.
    "accesses" GetAccesses {
        most: u32,
    } -> AccessLog;

    /// Records interrupts, tasks, messages and what is written to some variables
    /// with their time, over the SWO pin. The tasks of an operating system need
    /// the place of one of the four variables. `timing.stop` ends it.
    "timeline.start" StartTimeline {
        #[serde(default)]
        expressions: Vec<String>,
    } -> ();

    /// A part of it. Also possible after the end.
    "timeline" GetTimeline {
        /// Seconds since the start. The newest part without it.
        #[serde(default)]
        end: Option<f64>,
        seconds: f64,
        /// Joins what is closer together than this part of the time, for a
        /// picture that is so many pixels wide. Zero joins nothing.
        #[serde(default)]
        parts: u32,
    } -> Timeline;

    /// What was received since the start. Also possible after the end.
    "timing" GetTiming {} -> Timing;

    /// The threads of FreeRTOS, Zephyr or ThreadX. The core must be halted.
    "threads" GetThreads {} -> Threads;

    /// Queues, semaphores, timers and the like of FreeRTOS, Zephyr or ThreadX. The core
    /// must be halted.
    "objects" GetObjects {} -> Objects;

    /// The memory that the program has taken with `malloc` or `pvPortMalloc`.
    /// The core must be halted.
    "heap" GetHeap {} -> Heaps;

    /// The option bytes and the protection of an STM32, and what they mean. This
    /// only reads, also while the program runs.
    "options" GetOptionBytes {} -> OptionBytes;

    /// What a change of option bytes would do. This changes nothing.
    "options.plan" PlanOptionBytes {
        changes: Vec<OptionChange>,
    } -> OptionPlan;

    /// Changes option bytes, and answers with those that the chip has then.
    /// `confirm` is the code of the plan for the same changes. An STM32F4
    /// goes with every probe or emulated, others need an ST-LINK.
    "options.set" SetOptionBytes {
        changes: Vec<OptionChange>,
        confirm: String,
        /// The user knows that the whole flash is erased.
        #[serde(default)]
        erase: bool,
    } -> OptionBytes;

    /// Looks at another thread: its functions, variables and registers. Until
    /// the program runs again, or without an `id`.
    "threads.select" SelectThread {
        #[serde(default)]
        id: Option<u32>,
    } -> State;

    /// The cores of a chip that are debugged together, and where each one
    /// stands. They must be halted.
    "cores" GetCores {} -> Cores;

    /// Looks at another core: its functions, variables and registers. Steps go
    /// there too. Running and halting always mean all cores.
    "cores.select" SelectCore {
        index: u32,
    } -> State;

    /// The variables of an active function.
    "locals" GetLocals {
        #[serde(default)]
        frame: usize,
        #[serde(default)]
        format: Format,
    } -> Vec<Named>;

    /// The value of an expression such as `motor.pid[2].gain`. Variables with
    /// a fixed place can be read while the program runs.
    "evaluate" Evaluate {
        expression: String,
        #[serde(default)]
        frame: usize,
        #[serde(default)]
        format: Format,
    } -> Variable;

    /// Changes a variable or a register.
    "assign" Assign {
        expression: String,
        value: String,
        #[serde(default)]
        frame: usize,
    } -> Variable;

    /// All variables with a fixed address.
    "statics" ListStatics {} -> Vec<Static>;

    "registers" GetRegisters {} -> Vec<RegisterValue>;

    "registers.write" WriteRegister { name: String, value: u32, } -> Done;

    /// Reads memory of any kind: flash, RAM, or the registers of peripherals.
    "memory.read" ReadMemory {
        /// A number or an expression, for example `0x20000000` or `&motor`.
        address: String,
        length: u32,
    } -> Memory;

    /// The same memory as the variables in it, down to members and elements,
    /// with the places between them.
    "memory.variables" DescribeMemory {
        address: String,
        length: u32,
        #[serde(default)]
        format: Format,
    } -> Vec<Cell>;

    "memory.write" WriteMemory {
        address: String,
        #[serde(with = "hex")]
        data: Vec<u8>,
    } -> Done;

    /// The peripherals of the chip, from the description of its manufacturer.
    "peripherals" ListPeripherals {} -> Vec<PeripheralEntry>;

    /// The registers of a peripheral, without their values.
    "peripherals.describe" DescribePeripheral { name: String, } -> Vec<PeripheralRegister>;

    /// Registers with this text in their name or description, the best first.
    /// `TIM2.CR` looks only in TIM2.
    "peripherals.find" FindRegisters { text: String, } -> Vec<RegisterEntry>;

    /// What code such as `TIM2->CR1` or `TIM_CR1_CEN` means. `None` if it is no
    /// register, or if the description of the chip is not on this computer.
    "peripherals.explain" ExplainRegister { code: String, } -> Option<RegisterMeaning>;

    /// Reads all registers of `GPIOA`, or the single one of `GPIOA.ODR`.
    /// Registers that change when they are read are read only alone.
    "peripherals.read" ReadPeripheral { path: String, } -> Vec<PeripheralValue>;

    /// Changes a register, `GPIOA.ODR`, or a field, `GPIOA.ODR.ODR5`.
    "peripherals.write" WritePeripheral {
        path: String,
        /// A number, or the name of one of the choices of a field.
        value: String,
    } -> Done;

    /// Chooses the variables that this client wants to follow. They arrive as
    /// `samples` events, also while the program runs.
    "watch" SetWatch {
        expressions: Vec<String>,
        /// Wanted samples per second.
        rate: u32,
        #[serde(default)]
        format: Format,
    } -> Done;

    /// Sends text to the program, where it arrives as RTT input.
    "log.send" SendLog { text: String, } -> Done;
}

/// From which sources the program on the chip was built.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProgramOrigin {
    /// This computer remembers the build.
    pub known: bool,
    /// It is the program that the project has built last.
    pub is_current: bool,
    /// There is no program: the flash is empty.
    #[serde(default)]
    pub is_empty: bool,
    /// Seconds since 1970.
    pub built: Option<i64>,
    /// The ELF file, below the folder of the project.
    pub program: String,
    pub commit: Option<SourceCommit>,
    /// Files that differed from the commit, not more than 20.
    pub changed: Vec<String>,
    pub number_changed: usize,
    /// Nothing else differed, and nothing changed during the build.
    pub certain: bool,
}

/// Only the `id` is known if the commit is gone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceCommit {
    pub id: String,
    pub subject: String,
    pub author: String,
    pub time: i64,
}

/// The options that a new build profile begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProfileKind {
    /// Those of the project.
    #[default]
    Same,
    /// Small and fast, without checks.
    Release,
    /// Easy to debug, with checks.
    Debug,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepKind {
    /// To the next line, through called functions.
    Over,
    /// To the next line, also in a called function.
    Into,
    /// Until the function returns.
    Out,
    Instruction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbeEntry {
    /// For the project file.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChipEntry {
    pub name: String,
    #[serde(default)]
    pub manufacturer: String,
    /// Similar chips, such as `STM32F4`.
    #[serde(default)]
    pub family: String,
    /// What Blinkwright can debug it with. Empty for cores that it does not
    /// know.
    #[serde(default)]
    pub probes: Vec<String>,
    pub sources: Vec<String>,
    /// Versions of the installed catalogs, keyed by source name. Omitted if unknown.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_versions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cube_variants: Vec<CubeVariant>,
    /// Available project generators. Tool availability and builds are checked separately.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub build_starters: Vec<BuildStarter>,
    /// Targets declared for builds by an installed SDK.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sdk_build_targets: Vec<SdkBuildTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter_layout: Option<StarterLayout>,
    /// Exact debugger device names for individual cores when reported by a vendor.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub core_targets: Vec<CoreTarget>,
    /// Historical test results for the exact chip and probe combinations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hardware_evidence: Vec<HardwareEvidence>,
    /// Differences to review before using the starter's memory map.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discrepancies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildProfile {
    pub name: String,
    pub configure: String,
    pub command: String,
    pub binary_dir: Option<String>,
    pub suggested_program: Option<String>,
    #[serde(default)]
    pub is_chosen: bool,
    /// Only for Zephyr.
    #[serde(default)]
    pub board: String,
    /// What the profile adds to the files that Zephyr takes by itself.
    #[serde(default)]
    pub files: Vec<String>,
}

/// One of the programs that a build of Zephyr makes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramImage {
    pub name: String,
    pub role: ImageRole,
    pub board: String,
    /// Such as `cpunet`. Empty if the chip has only one.
    pub core: String,
    /// Seen from the project, as all files here.
    pub file: Option<String>,
    /// What a device takes as an update.
    pub update: Option<String>,
    /// Bytes of the update, or of the program in the flash.
    pub size: Option<u64>,
    /// Only if a bootloader starts this program.
    pub signature: Option<ImageSignature>,
    pub version: String,
    /// Blinkwright cannot write it yet, because it needs the debug port of its
    /// own core.
    pub needs_own_port: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageRole {
    Program,
    Bootloader,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSignature {
    /// Comes with MCUboot, so everybody can sign an update with it.
    PublicKey(String),
    OwnKey(String),
    /// The bootloader takes everything.
    Nothing,
}

/// A device that is near, found over Bluetooth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BluetoothDevice {
    /// Stands where a request wants a port.
    pub port: String,
    /// Empty if it does not tell one.
    pub name: String,
    /// In dBm. Nearer to zero is nearer.
    pub strength: Option<i16>,
    /// It says itself that it takes updates. Many that do, do not say so.
    pub takes_updates: bool,
}

/// How the program of a Zephyr project can take updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateWays {
    /// Others can connect with it over Bluetooth, so updates could come that
    /// way too.
    pub uses_bluetooth: bool,
    pub over_bluetooth: bool,
}

/// A program in one of the slots of a device with MCUboot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceImage {
    /// Counts the cores that have a program of their own.
    pub image: u64,
    pub slot: u64,
    pub version: String,
    pub runs: bool,
    /// The bootloader stays with it, or goes back to it.
    pub confirmed: bool,
    pub starts_next: bool,
}

/// How a device was after an update, as it said itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceUpdate {
    pub version: String,
    /// Otherwise the old program is back after the next restart.
    pub kept: bool,
    /// This very program ran before, so nothing was sent.
    pub was_there: bool,
    pub seconds: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectTests {
    /// Empty if the project has none yet.
    pub tests: Vec<ProjectTest>,
    /// Where they run if nobody names a board. `None` if there is no such one.
    pub board: Option<TestBoard>,
    /// Why there is no board.
    pub problem: String,
    /// All that can run tests on this computer, the best one first.
    pub boards: Vec<String>,
    /// The board of the project, if tests can run on it when it is connected.
    pub device: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTest {
    /// Such as `app.first`.
    pub name: String,
    /// Seen from the project.
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestBoard {
    pub name: String,
    /// Otherwise the tests are only built.
    pub runs: bool,
    /// A board on the desk, not an emulated one.
    pub real: bool,
    /// Why it is not simply the board of the project. Empty if it is.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TestReport {
    /// Only if at least one test passed, and nothing went wrong.
    pub success: bool,
    pub cancelled: bool,
    pub seconds: f32,
    pub board: TestBoard,
    pub counts: TestCounts,
    pub suites: Vec<TestSuite>,
    /// Why nothing ran, or why Twister itself failed. Empty otherwise.
    pub problem: String,
    /// The folder with all logs, seen from the project.
    pub output: String,
}

/// Cases, and tests that have none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestCounts {
    pub passed: u32,
    pub failed: u32,
    pub errors: u32,
    pub blocked: u32,
    pub skipped: u32,
    pub only_built: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    Passed,
    Failed,
    /// It could not be built or started.
    Error,
    /// Something before it failed, so it never ran.
    Blocked,
    /// Not meant for this board, or switched off by its author.
    Skipped,
    /// For a board that is not emulated. It proves only that it can be built.
    OnlyBuilt,
}

/// One entry of a `testcase.yaml`, which is a program of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TestSuite {
    pub name: String,
    pub board: String,
    pub outcome: TestOutcome,
    pub reason: String,
    /// The first error of the compiler.
    pub place: Option<SourceLine>,
    pub build_seconds: f32,
    pub run_seconds: f32,
    pub cases: Vec<TestCase>,
    /// The end of what it printed, or of its build. Only if it failed.
    pub log: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TestCase {
    /// Such as `first.adds` for `ZTEST(first, test_adds)`.
    pub name: String,
    pub outcome: TestOutcome,
    /// What was expected, if it failed.
    pub reason: String,
    /// Where it failed.
    pub place: Option<SourceLine>,
    pub seconds: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLine {
    pub file: PathBuf,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildStarter {
    pub id: String,
    pub framework: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_sdk_version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SdkBuildTarget {
    pub sdk: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub target: String,
}

/// Address ranges used by the reviewed starter, independent of vendor memory totals.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StarterLayout {
    pub core: String,
    pub banks: Vec<MemoryBank>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemoryBank {
    pub name: String,
    pub origin: u64,
    pub length: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoreTarget {
    pub device: String,
    pub core: String,
    pub source: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HardwareEvidence {
    pub setup: String,
    pub board: String,
    pub date: String,
    pub version: String,
    pub computer: String,
    pub probe: String,
    pub speed_khz: u32,
    pub flash: Vec<RecordedCheck>,
    pub debug: Vec<RecordedCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other: Vec<RecordedCheck>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordedCheck {
    pub id: String,
    pub outcome: CheckOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckOutcome {
    Passed,
    Failed,
    Skipped,
}

/// CubeMX totals are catalog hints. They don't specify addressable memory banks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CubeVariant {
    pub reference: String,
    pub package: String,
    pub cores: Vec<String>,
    pub flash_kib: Option<u32>,
    pub ram_kib: Option<u32>,
}

impl CubeVariant {
    fn summary(&self) -> String {
        let mut parts = vec![
            self.reference.clone(),
            self.package.clone(),
            self.cores.join(" + "),
        ];
        if let Some(size) = self.flash_kib {
            parts.push(format!("{size}K flash"));
        }
        if let Some(size) = self.ram_kib {
            parts.push(format!("{size}K RAM"));
        }
        parts.retain(|p| !p.is_empty());
        parts.join(" · ")
    }
}

impl CubeVariant {
    fn matches(&self, upper: &str) -> bool {
        std::iter::once(&self.reference)
            .chain([&self.package])
            .chain(self.cores.iter())
            .any(|field| field.to_ascii_uppercase().contains(upper))
    }
}

impl ChipEntry {
    pub fn matches_catalog(&self, query: &str) -> bool {
        let text = query.trim().to_ascii_uppercase();
        self.name.to_ascii_uppercase().contains(&text)
            || self.manufacturer.to_ascii_uppercase().contains(&text)
            || self.cube_variants.iter().any(|v| v.matches(&text))
            || self
                .starter_layout
                .as_ref()
                .is_some_and(|layout| layout.core.to_ascii_uppercase().contains(&text))
            || self
                .sdk_build_targets
                .iter()
                .any(|target| target.target.to_ascii_uppercase().contains(&text))
            || self.core_targets.iter().any(|target| {
                target.device.to_ascii_uppercase().contains(&text)
                    || target.core.to_ascii_uppercase().contains(&text)
            })
    }

    pub fn description(&self, query: &str) -> String {
        let sources = self
            .sources
            .iter()
            .map(|source| match self.source_versions.get(source) {
                Some(version) => format!("{source} {version}"),
                None => source.clone(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let mut text = String::new();
        let upper = query.trim().to_ascii_uppercase();
        let show_all = self.name.to_ascii_uppercase().contains(&upper);
        let mut matches = self
            .cube_variants
            .iter()
            .filter(|v| show_all || v.matches(&upper));
        if let Some(first) = matches.next() {
            let more = matches.count();
            text.push_str(&first.summary());
            if more > 0 {
                text.push_str(&format!(" (+{more} more)"));
            }
        }
        if !text.is_empty() && !sources.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(&sources);
        for detail in self.details() {
            text.push_str(" · ");
            text.push_str(&detail);
        }
        text
    }

    fn details(&self) -> Vec<String> {
        let mut details = Vec::new();
        if !self.build_starters.is_empty() {
            details.push(format!(
                "Starters: {}",
                self.build_starters
                    .iter()
                    .map(|s| match &s.required_sdk_version {
                        Some(version) => format!("{} (requires SDK {version})", s.id),
                        None => s.id.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for target in &self.sdk_build_targets {
            details.push(format!("{} build target: {}", target.sdk, target.target));
        }
        if let Some(layout) = &self.starter_layout {
            details.push(format!(
                "Starter layout: {} · {}",
                layout.core,
                layout
                    .banks
                    .iter()
                    .map(|bank| format!(
                        "{} {:#010X} + {} KiB",
                        bank.name,
                        bank.origin,
                        bank.length / 1024
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for target in &self.core_targets {
            details.push(format!(
                "{} {} device: {} ({})",
                target.source, target.version, target.device, target.core
            ));
        }
        for evidence in self.hardware_evidence.iter().take(3) {
            let summary = |checks: &[RecordedCheck]| {
                let count = |outcome| {
                    checks
                        .iter()
                        .filter(|check| check.outcome == outcome)
                        .count()
                };
                format!(
                    "{} passed, {} failed, {} skipped",
                    count(CheckOutcome::Passed),
                    count(CheckOutcome::Failed),
                    count(CheckOutcome::Skipped)
                )
            };
            details.push(format!(
                "Recorded {} on {} ({}, Blinkwright {}) · flash {} · debug {}",
                evidence.date,
                evidence.board,
                evidence.probe,
                evidence.version,
                summary(&evidence.flash),
                summary(&evidence.debug)
            ));
        }
        if self.hardware_evidence.len() > 3 {
            details.push(format!(
                "{} more recorded hardware results",
                self.hardware_evidence.len() - 3
            ));
        }
        const SHOWN_DISCREPANCIES: usize = 3;
        details.extend(self.discrepancies.iter().take(SHOWN_DISCREPANCIES).cloned());
        if self.discrepancies.len() > SHOWN_DISCREPANCIES {
            details.push(format!(
                "{} more discrepancies",
                self.discrepancies.len() - SHOWN_DISCREPANCIES
            ));
        }
        details
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoardEntry {
    /// For the project file.
    pub id: String,
    pub name: String,
    /// Who makes the chip on it.
    #[serde(default)]
    pub manufacturer: String,
    /// Similar chips, such as `nRF52`.
    #[serde(default)]
    pub family: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceChange {
    /// A name like `uart0`, or a path.
    pub device: String,
    /// `status` turns a device on or off. `pin:UART_TX` moves a signal to the
    /// pin in the value.
    pub property: String,
    /// `okay` or `disabled` for the status, `y` or `n` for a switch, numbers,
    /// a text, or references like `&gpio0 13 1`.
    pub value: String,
}

/// A device that the user connects to the board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewDevice {
    /// For example `bosch,bme280`.
    pub compatible: String,
    /// For example `i2c0`.
    pub bus: String,
    /// On I2C, or the number of the select pin on SPI.
    pub address: u32,
    /// A new select pin on SPI, for example `P0.21`.
    #[serde(default)]
    pub select: String,
    /// Made from `compatible` if empty.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub properties: Vec<NewProperty>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewProperty {
    pub name: String,
    pub value: String,
}

/// A name can leave out the end `_partition`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum PartitionChange {
    /// The others make room, first of all the slots for the program.
    Resize {
        name: String,
        size: u64,
    },
    /// Exactly there. The others stay where they are.
    Place {
        name: String,
        offset: u64,
        size: u64,
    },
    Add {
        /// Empty for the flash with the program.
        #[serde(default)]
        memory: String,
        name: String,
        size: u64,
    },
    Remove {
        name: String,
    },
    /// Room for a bootloader, two versions of the program, and settings.
    Divide {
        #[serde(default)]
        memory: String,
    },
    /// As the board has it.
    Reset {},
}

/// How the flash of a Zephyr project is divided.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Partitions {
    /// Where changes are saved, seen from the project folder.
    pub file: String,
    /// The same for the bootloader, if the project builds one.
    pub bootloader_file: String,
    pub memories: Vec<PartitionMemory>,
    /// Whether the last build puts the program into its partition. Without a
    /// bootloader it begins at the start and can take all of the flash.
    pub uses_partition: bool,
    pub warnings: Vec<String>,
    /// Why the changes are not possible. Then nothing can be saved.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartitionMemory {
    pub name: String,
    pub size: u64,
    /// In the chip. A memory beside it has none.
    pub address: Option<u64>,
    /// What is erased together. 0 if it is not known or differs.
    pub block: u64,
    /// It has the program.
    pub is_main: bool,
    /// The largest new partition that the others leave.
    pub room: u64,
    pub can_divide: bool,
    pub partitions: Vec<FlashPartition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlashPartition {
    /// A label such as `storage_partition`, or a path.
    pub name: String,
    pub title: String,
    /// From the start of the memory.
    pub offset: u64,
    pub size: u64,
    /// The largest size that the others leave.
    pub most: u64,
    pub holds_program: bool,
    /// Why it cannot be changed here, or empty.
    pub locked: String,
    /// The project changes what the board has.
    pub own: bool,
}

/// Something that Zephyr has a driver for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub compatible: String,
    pub title: String,
    /// `i2c` or `spi`.
    pub bus: String,
    pub help: String,
    /// What must be set.
    pub needs: Vec<DeviceProperty>,
}

/// What Zephyr knows of the hardware: the chip and the board around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceTree {
    /// What the board calls itself.
    pub board: String,
    /// Where changes are saved, seen from the project folder. It may not exist.
    pub file: String,
    /// Its files changed after the last build, which does not have that yet.
    pub outdated: bool,
    pub devices: Vec<Device>,
    /// What the changes bring into conflict.
    pub warnings: Vec<String>,
    /// Why Zephyr would not accept the changes.
    pub problems: Vec<String>,
    /// Kconfig options that the drivers of new devices need and that are off.
    pub options: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub path: String,
    /// `i2c` or `spi` if others can be connected to it.
    pub bus: String,
    pub name: String,
    pub labels: Vec<String>,
    pub title: String,
    pub compatible: String,
    /// For example `Communication`.
    pub group: String,
    pub on: bool,
    /// The project sets something of it.
    pub own: bool,
    pub address: Option<u64>,
    pub size: Option<u64>,
    /// What Zephyr or the program uses it for, for example `console`.
    pub uses: Vec<String>,
    pub pins: Vec<DevicePin>,
    pub properties: Vec<DeviceProperty>,
    pub help: String,
}

impl Device {
    /// Whether all words are in its names, texts or pins.
    pub fn matches(&self, words: &str) -> bool {
        let pins = self.pins.iter().map(|pin| pin.name.as_str());
        let names = [&self.name, &self.title, &self.compatible, &self.group];
        let all = names.into_iter().map(String::as_str);
        let all = all.chain(self.labels.iter().chain(&self.uses).map(String::as_str));
        let text = all.chain(pins).collect::<Vec<_>>().join("\n");
        let text = text.to_lowercase();
        let mut words = words.split_whitespace();
        words.all(|word| text.contains(&word.to_lowercase()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DevicePin {
    /// For example `PA5`. Empty if only its role is known.
    pub name: String,
    pub role: String,
    pub note: String,
    /// Other devices that are on and use the same pin.
    pub shared: Vec<String>,
    /// Where it can move to. Empty if that is not known.
    pub options: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Switch,
    Number,
    Numbers,
    Bytes,
    Text,
    Texts,
    Reference,
    /// Can only be read here.
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceProperty {
    pub name: String,
    pub kind: DeviceKind,
    /// Without `is_set`, this is what the driver assumes, or empty.
    pub value: String,
    pub is_set: bool,
    /// Set by the project itself.
    pub own: bool,
    pub required: bool,
    /// All possible values, if they are limited.
    pub options: Vec<String>,
    pub help: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigChange {
    /// Without `CONFIG_`.
    pub name: String,
    /// `y`, `n`, a number or a text. To choose one of several, `y` for it.
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// Where changes are saved, seen from the project folder.
    pub file: String,
    /// All that can be set, in the order of the menus.
    pub entries: Vec<ConfigEntry>,
    /// What the search found and what needs other options first.
    pub unavailable: Vec<ConfigEntry>,
    /// What the changes also do to other options.
    pub effects: Vec<ConfigEffect>,
    /// Why some changes are not possible. Then nothing can be saved.
    pub problems: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigKind {
    Switch,
    Number,
    Hex,
    Text,
    /// One of `options`.
    Choice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigEntry {
    /// Without `CONFIG_`. Most choices have none.
    pub name: String,
    pub prompt: String,
    pub menu: Vec<String>,
    pub kind: ConfigKind,
    /// `y` or `n` for a switch, the name of an option for a choice.
    pub value: String,
    pub help: String,
    pub range: Option<(String, String)>,
    pub options: Vec<ConfigOption>,
    /// The project sets it itself.
    pub own: bool,
    /// Others need this switch, so it cannot change.
    pub fixed_by: Vec<String>,
    /// What must be set first.
    pub needs: Vec<String>,
}

impl ConfigEntry {
    /// Whether the name, the text or one of the choices has all these words.
    pub fn matches(&self, words: &str) -> bool {
        let mut text = format!("{} {}", self.name, self.prompt).to_lowercase();
        for option in &self.options {
            text += &format!(" {} {}", option.name, option.prompt).to_lowercase();
        }
        let words = words.to_lowercase();
        words
            .split_whitespace()
            .all(|word| text.contains(word.strip_prefix("config_").unwrap_or(word)))
    }
}

/// An option of Kconfig, to be written into a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownOption {
    /// Without `CONFIG_`.
    pub name: String,
    pub prompt: String,
    pub kind: ConfigKind,
    pub value: String,
    /// Shortened, because there are thousands.
    pub help: String,
    /// What must be set first.
    pub needs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnownDevices {
    pub nodes: Vec<KnownNode>,
    /// All that Zephyr has a description for.
    pub names: Vec<KnownName>,
    pub kinds: Vec<KnownKind>,
}

/// A device of the board that others can refer to with `&label`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownNode {
    pub labels: Vec<String>,
    pub path: String,
    pub compatible: String,
    pub on: bool,
    pub title: String,
}

/// A value for `compatible`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownName {
    pub compatible: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownKind {
    pub compatible: String,
    pub help: String,
    pub properties: Vec<DeviceProperty>,
    /// Those of the nodes inside of it, such as each light of `gpio-leds`.
    pub inner: Vec<DeviceProperty>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigOption {
    pub name: String,
    pub prompt: String,
    pub help: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigEffect {
    pub name: String,
    pub prompt: String,
    pub from: String,
    pub to: String,
    /// It could not be set before, and now has its usual value.
    pub is_new: bool,
}

/// Writes one kind of external flash on one board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoaderEntry {
    /// For the project file.
    pub name: String,
    /// The board or chip that it was made for.
    pub board: String,
    /// Made for a board with exactly this chip.
    pub for_chip: bool,
    pub address: u32,
    pub size: u32,
    /// So much is erased together.
    pub sector: u32,
}

impl LoaderEntry {
    /// `64 MiB at 0x90000000`.
    pub fn place(&self) -> String {
        let (size, unit) = match self.size {
            size if size >= 1 << 20 => (size >> 20, "MiB"),
            size => (size >> 10, "KiB"),
        };
        format!("{size} {unit} at {:#010x}", self.address)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PortEntry {
    /// For the project file.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildReport {
    pub success: bool,
    #[serde(default)]
    pub cancelled: bool,
    pub seconds: f32,
    pub problems: Vec<Problem>,
    /// It failed only because Windows does not allow long paths yet.
    #[serde(default)]
    pub can_allow_long_paths: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    /// Whether more is being received.
    pub active: bool,
    pub core_clock_hz: u32,
    /// Speed of the pin.
    pub bits_per_second: u32,
    /// How long the core has run meanwhile.
    pub seconds: f64,
    /// Places in the program that were seen.
    pub samples: u32,
    /// How often the chip had more to send than the pin can carry.
    pub lost: u32,
    /// Part of the time in which the core sleeps, from 0 to 1.
    pub sleep: f32,
    /// Where the rest of the time goes, the largest part first.
    pub functions: Vec<FunctionTime>,
    pub interrupts: Vec<InterruptTime>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AccessLog {
    /// Whether more is being received.
    pub active: bool,
    /// How long the core has run meanwhile.
    pub seconds: f64,
    /// How often the chip had more to send than the pin can carry.
    pub lost: u32,
    pub variables: Vec<LoggedVariable>,
    pub entries: Vec<AccessEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoggedVariable {
    pub expression: String,
    pub reads: u32,
    pub writes: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccessEntry {
    /// Time of the core since the start.
    pub seconds: f64,
    pub variable: String,
    pub written: bool,
    pub value: String,
    pub number: Option<f64>,
    /// Where the program did it. Only known for writing, and if writing alone
    /// is recorded.
    pub function: Option<String>,
    pub location: Option<Location>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    /// Whether more is being received.
    pub active: bool,
    /// How long the core has run since the start.
    pub seconds: f64,
    /// Before this, some events are forgotten.
    pub oldest: f64,
    /// How often the chip had more to send than the pin can carry.
    pub lost: u32,
    /// The part of the time that follows, in seconds since the start.
    pub start: f64,
    pub end: f64,
    /// The chip tells no shorter times than this, in seconds.
    pub step: f64,
    /// Where something is missing.
    pub gaps: Vec<f64>,
    pub lanes: Vec<Lane>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneKind {
    Interrupt,
    Task,
    Variable,
    Messages,
}

/// Interrupts and tasks have spans, the others have points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub kind: LaneKind,
    pub name: String,
    /// How often it happened in this part of the time.
    pub count: u32,
    /// Seconds with it. More important interrupts in between are included.
    pub busy: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
}

impl Lane {
    pub fn of_points(kind: LaneKind, name: String, points: Vec<Point>) -> Self {
        Self {
            kind,
            name,
            count: points.len() as u32,
            busy: 0.0,
            spans: Vec::new(),
            points,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: f64,
    pub text: String,
    pub number: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FunctionTime {
    pub name: String,
    pub location: Option<Location>,
    /// Part of the time, from 0 to 1.
    pub share: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InterruptTime {
    /// As the core counts them: the first one of the chip is 16.
    pub number: u16,
    /// The function that handles it, or the name of the exception.
    pub name: String,
    pub count: u32,
    pub per_second: f32,
    /// Duration in microseconds, with more important ones in between.
    pub shortest_us: f32,
    pub average_us: f32,
    pub longest_us: f32,
    /// Part of the time, from 0 to 1.
    pub share: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cores {
    pub cores: Vec<Core>,
    /// The one that the other requests look at.
    pub selected: u32,
}

impl Cores {
    /// Whether there is more to see than the first core.
    pub fn are_used(&self) -> bool {
        self.cores.iter().filter(|core| core.is_used).count() > 1
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Core {
    pub index: u32,
    /// False while it waits until the program starts it.
    pub is_used: bool,
    pub address: u32,
    /// Where `function` is in the active functions of the core.
    pub frame: usize,
    /// The function of the project that runs or has called the one that does.
    pub function: Option<String>,
    pub location: Option<Location>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Threads {
    /// `FreeRTOS`, `Zephyr` or `ThreadX`.
    pub system: String,
    /// The most important ones first.
    pub threads: Vec<Thread>,
    /// The one that the other requests look at, if not the running one.
    pub selected: Option<u32>,
}

/// The settings that an STM32 keeps in its flash and loads when it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionBytes {
    /// The name that ST gives to all chips with these option bytes.
    pub chip: String,
    pub groups: Vec<OptionGroup>,
    /// Some are left out, see `INCOMPLETE`.
    pub incomplete: bool,
}

impl OptionBytes {
    pub const INCOMPLETE: &str = "Some are missing: they could not be read, or reading alone does \
                                  not tell whether this chip has them.";
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionGroup {
    pub name: String,
    pub options: Vec<OptionByte>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionByte {
    pub name: String,
    pub description: String,
    pub address: u32,
    /// Its lowest bit in the word at `address`.
    pub bit: u32,
    /// Number of bits.
    pub width: u32,
    pub value: u32,
    /// What this value does, if ST tells it.
    pub meaning: Option<String>,
    /// Other values that ST names.
    pub choices: Vec<OptionChoice>,
    pub changeable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionChoice {
    pub value: u32,
    pub meaning: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionChange {
    pub name: String,
    pub value: u32,
}

/// What a change of option bytes does, for the user to confirm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionPlan {
    pub steps: Vec<OptionStep>,
    pub effects: Vec<OptionEffect>,
    /// The chip erases its whole flash.
    pub erases: bool,
    /// The changes that bring back the present values.
    pub back: Vec<OptionChange>,
    /// Going back erases the whole flash.
    pub back_erases: bool,
    /// What `SetOptionBytes` wants.
    pub confirm: String,
}

/// Something that the change does besides the new values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionEffect {
    pub kind: EffectKind,
    /// Enough to decide.
    pub headline: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    /// Something is lost.
    Loss,
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionStep {
    pub name: String,
    pub width: u32,
    pub from: u32,
    pub to: u32,
    pub from_meaning: Option<String>,
    pub to_meaning: Option<String>,
}

impl OptionStep {
    /// The old and the new value.
    pub fn values(&self) -> (String, String) {
        (hex(self.from, self.width), hex(self.to, self.width))
    }

    /// For example `BOR_LEV: 0x3 to 0x0, BOR Level 3`.
    pub fn text(&self) -> String {
        let (from, to) = self.values();
        let meaning = self.to_meaning.as_ref();
        let meaning = meaning.map_or_else(String::new, |text| format!(", {text}"));
        format!("{}: {from} to {to}{meaning}", self.name)
    }
}

/// With as many digits as the bits can have.
fn hex(value: u32, width: u32) -> String {
    format!("0x{value:0digits$X}", digits = width.div_ceil(4) as usize)
}

impl OptionByte {
    /// The value with as many digits as it can have.
    pub fn hex(&self) -> String {
        hex(self.value, self.width)
    }

    pub fn explained(&self) -> &str {
        self.meaning.as_deref().unwrap_or(&self.description)
    }
}

/// A program can have the heap of its system and that of the C library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heaps {
    pub heaps: Vec<Heap>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Heap {
    /// Such as `FreeRTOS heap_4`.
    pub name: String,
    pub start: u32,
    /// All bytes, with what the heap needs for itself.
    pub size: u32,
    pub used: u32,
    pub free: u32,
    /// No larger piece can be taken at once.
    pub largest_free: u32,
    /// The fewest free bytes since the start, if the heap counts them.
    pub lowest_free: Option<u32>,
    /// How often memory was taken and given back, if the heap counts it.
    pub taken: Option<u32>,
    pub given_back: Option<u32>,
    /// The heap asks for more memory when it is full, so `free` is not all.
    pub grows: bool,
    /// Used and free ones, by address.
    pub blocks: Vec<HeapBlock>,
    /// More blocks than those in `blocks`.
    pub more_blocks: u32,
    /// Why not all of it could be read.
    pub problem: Option<HeapProblem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeapBlock {
    /// What the program got, behind the part that the heap needs itself.
    pub address: u32,
    /// All bytes, with that part.
    pub size: u32,
    pub used: bool,
    /// A variable that points to it, or the task or queue in it.
    pub owner: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum HeapProblem {
    /// The part before a block makes no sense.
    Damaged {
        address: u32,
        /// The block before it, which was probably written past its end.
        before: Option<u32>,
    },
    /// This heap does not tell where its used blocks are.
    OnlyFree,
}

impl Heap {
    /// How much of the free memory is not in its largest piece, in percent.
    pub fn fragmentation(&self) -> u32 {
        match self.free {
            0 => 0,
            free => 100 - (u64::from(self.largest_free) * 100 / u64::from(free)) as u32,
        }
    }
}

impl HeapProblem {
    /// What it means, and what to do next.
    pub fn text(&self) -> String {
        match self {
            Self::Damaged { address, before } => {
                let place = match before {
                    Some(before) => format!(
                        "The block at {before:#010x} was probably written past its end. \
                         Set a data breakpoint at {address:#010x} to find who does it."
                    ),
                    None => format!("Something has written to {address:#010x}."),
                };
                format!("The heap is damaged at {address:#010x}. {place}")
            }
            Self::OnlyFree => "This heap does not tell where its used blocks are, \
                 so only free ones are listed."
                .into(),
        }
    }
}

/// What threads use to talk to each other and to wait.
/// One line can need several places, and lines with the same code share them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slots {
    pub lines_used: usize,
    pub lines: usize,
    pub variables_used: usize,
    pub variables: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Objects {
    pub system: String,
    pub objects: Vec<Object>,
    /// How long the ticks of the timers are, if the program tells it.
    pub ticks_per_second: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Object {
    /// The address of its description.
    pub id: u32,
    pub kind: ObjectKind,
    /// The one that the program gave it, or its variable.
    pub name: Option<String>,
    /// Messages in a queue, what a semaphore has left, used blocks or bytes of
    /// memory, or how often the owner took a mutex.
    pub count: Option<u32>,
    /// The highest possible `count`.
    pub most: Option<u32>,
    /// The bits that are set, for events.
    pub bits: Option<u32>,
    /// The thread that has the mutex.
    pub owner: Option<String>,
    pub timer: Option<Timer>,
    pub waiting: Vec<Waiter>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ObjectKind {
    Queue,
    Semaphore,
    Mutex,
    Events,
    Timer,
    Memory,
}

impl ObjectKind {
    pub fn text(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Semaphore => "semaphore",
            Self::Mutex => "mutex",
            Self::Events => "events",
            Self::Timer => "timer",
            Self::Memory => "memory",
        }
    }
}

impl Object {
    /// The state in words.
    pub fn state(&self, ticks_per_second: Option<u32>) -> String {
        if let Some(timer) = &self.timer {
            return timer.state(ticks_per_second);
        }
        if let Some(bits) = self.bits {
            return format!("bits {bits:#x}");
        }
        match (self.kind, self.count, self.most) {
            (ObjectKind::Mutex, count, _) => match &self.owner {
                Some(owner) if count > Some(1) => {
                    format!("taken by {owner}, {} times", count.unwrap_or(0))
                }
                Some(owner) => format!("taken by {owner}"),
                None => "free".into(),
            },
            (_, Some(count), Some(most)) => format!("{count} of {most}"),
            (_, Some(count), None) => count.to_string(),
            _ => String::new(),
        }
    }
}

impl Timer {
    fn state(&self, ticks_per_second: Option<u32>) -> String {
        let time = |ticks: u32| match ticks_per_second {
            Some(rate) if rate > 0 => {
                let microseconds = (f64::from(ticks) * 1e6 / f64::from(rate)).round();
                format!("{} ms", microseconds / 1e3)
            }
            _ => format!("{ticks} ticks"),
        };
        let mut parts = vec![match (self.active, self.left) {
            (true, Some(left)) => format!("ends in {}", time(left)),
            (true, None) => "active".into(),
            (false, _) => "stopped".into(),
        }];
        parts.push(match self.period {
            Some(period) => format!("every {}", time(period)),
            None => "once".into(),
        });
        parts.extend(self.function.clone());
        parts.join(", ")
    }
}

/// All times are in ticks of the system.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub active: bool,
    /// `None` for a timer that ends once.
    pub period: Option<u32>,
    /// Until it ends, if the system knows it exactly.
    pub left: Option<u32>,
    /// What it calls.
    pub function: Option<String>,
}

/// A thread that an object holds up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiter {
    pub thread: u32,
    pub name: String,
    /// Waits for room in a queue, not for a message.
    pub sends: bool,
}

/// A thread, or a task as FreeRTOS calls it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thread {
    /// The address of its description.
    pub id: u32,
    pub name: String,
    pub state: ThreadState,
    /// On which core it runs, if there are several.
    pub core: Option<u32>,
    /// As the system counts them. A high number is important for FreeRTOS, and
    /// a low one for Zephyr and ThreadX.
    pub priority: i32,
    pub stack: Option<ThreadStack>,
    /// Where `function` is in the active functions of the thread.
    #[serde(default)]
    pub frame: usize,
    /// The function of the program that waits, without those of the system that
    /// it has called.
    pub function: Option<String>,
    pub location: Option<Location>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThreadState {
    Running,
    /// Could run, but others are more important.
    Ready,
    /// For a queue, a semaphore or another event.
    Waiting,
    /// For some time.
    Sleeping,
    Suspended,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadStack {
    /// The lowest address.
    pub start: u32,
    pub size: u32,
    /// In bytes.
    pub used: Option<u32>,
    /// The most since the thread has started, if the system fills new stacks
    /// with a pattern.
    pub highest: Option<u32>,
    /// The most that the machine code of its functions can need, together with
    /// the registers that are saved when another thread runs.
    #[serde(default)]
    pub needed: Option<u32>,
    /// `needed` is only a lower limit: there are calls through pointers,
    /// functions that call themselves, or code without a name.
    #[serde(default)]
    pub needs_more: bool,
}

impl ThreadStack {
    /// The code can need more than there is.
    pub fn is_too_small(&self) -> bool {
        self.needed.is_some_and(|needed| needed > self.size)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    #[serde(flatten)]
    pub value: Variable,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegisterValue {
    pub name: String,
    pub value: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub address: u32,
    #[serde(with = "hex")]
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeripheralEntry {
    pub name: String,
    pub description: String,
    pub address: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegisterEntry {
    /// For example `TIM2.CR1`.
    pub path: String,
    pub description: String,
    pub address: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegisterMeaning {
    pub peripheral: String,
    /// The code names this very peripheral, and not a kind of them.
    pub exact: bool,
    pub register: PeripheralRegister,
    pub field: Option<PeripheralField>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeripheralRegister {
    pub name: String,
    pub description: String,
    pub address: u32,
    /// Number of bits.
    pub size: u32,
    pub readable: bool,
    pub writable: bool,
    pub changes_when_read: bool,
    /// Highest bits first.
    pub fields: Vec<PeripheralField>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeripheralField {
    pub name: String,
    pub description: String,
    /// The lowest bit.
    pub offset: u32,
    /// Number of bits.
    pub width: u32,
    pub writable: bool,
    #[serde(default)]
    pub choices: Vec<FieldChoice>,
}

impl PeripheralField {
    /// The part of a register that belongs to this field.
    pub fn value(&self, register: u32) -> u32 {
        let mask = u32::MAX >> (32 - self.width.clamp(1, 32));
        register.checked_shr(self.offset).unwrap_or(0) & mask
    }

    pub fn choice(&self, value: u32) -> Option<&FieldChoice> {
        self.choices.iter().find(|choice| choice.value == value)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldChoice {
    pub value: u32,
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeripheralValue {
    pub name: String,
    /// `None` if the register was not read.
    pub value: Option<u32>,
}

impl Breakpoint {
    pub fn location(&self) -> Location {
        Location {
            file: self.file.clone(),
            line: self.line,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_times_of_a_timer() {
        let timer = Timer {
            active: true,
            period: Some(1639),
            left: Some(10),
            function: Some("tick".into()),
        };
        assert_eq!(
            timer.state(None),
            "ends in 10 ticks, every 1639 ticks, tick"
        );
        // The clock of Nordic does not divide a second into milliseconds.
        let state = timer.state(Some(32768));
        assert_eq!(state, "ends in 0.305 ms, every 50.018 ms, tick");
    }
}
