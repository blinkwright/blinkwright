//! What can be written after `blinkwright`.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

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

/// What is connected to the chip of a new board.
#[derive(Args)]
#[group(id = "wiring", multiple = true, conflicts_with = "from")]
pub struct BoardWiring {
    /// Pin of the chip that sends messages, such as P0.06
    #[arg(long, value_name = "PIN")]
    pub console_tx: Option<String>,
    /// Pin of the chip that receives, such as P0.08
    #[arg(long, value_name = "PIN", requires = "console_tx")]
    pub console_rx: Option<String>,
    #[arg(long, value_name = "PIN")]
    pub led: Option<String>,
    /// The light shines if its pin is high
    #[arg(long, requires = "led")]
    pub led_high: bool,
    /// A button to ground
    #[arg(long, value_name = "PIN")]
    pub button: Option<String>,
    /// The board has a crystal of 32.768 kHz
    #[arg(long)]
    pub crystal: bool,
    /// The board has the coil for the DC/DC converter
    #[arg(long)]
    pub converter: bool,
    /// Divide the flash for MCUboot and two versions of the program
    #[arg(long)]
    pub bootloader: bool,
}

#[derive(Subcommand)]
pub enum Command {
    /// Read or authorize ordered local build programs as JSON
    Hooks {
        #[arg(long)]
        before: Option<String>,
        #[arg(long)]
        after: Option<String>,
        #[arg(long,conflicts_with_all=["before","after"])]
        clear: bool,
    },
    /// List, choose, add or remove builds: those of Zephyr, or CMake presets
    #[command(args_conflicts_with_subcommands = true)]
    Profiles {
        #[command(subcommand)]
        action: Option<ProfilesAction>,
        /// The profile to build from now on
        #[arg(long)]
        select: Option<String>,
        /// What it builds, if it is not the one that the list shows
        #[arg(long, requires = "select")]
        program: Option<String>,
    },
    /// Preview Markdown, Intel HEX segments or GNU linker regions and maps
    Preview {
        file: PathBuf,
        /// Show the record of an Intel HEX file with this address
        #[arg(long,value_parser=project::bytes::offset,conflicts_with_all=["region","reserve","compare","heap_stack","place","split_ram","section","remove_section","compiler"])]
        address: Option<u64>,
        /// Return the revised linker script without changing the original
        #[arg(long,num_args=3,value_names=["NAME","ORIGIN","LENGTH"])]
        region: Vec<String>,
        /// Declare a reserved address range in an unassigned gap
        #[arg(long,num_args=3,value_names=["NAME","ORIGIN","LENGTH"],conflicts_with_all=["region","compare"])]
        reserve: Vec<String>,
        /// Set the room for heap and stack, in an STM32 starter or a script of CubeMX
        #[arg(long,num_args=2,value_names=["HEAP","STACK"],conflicts_with_all=["region","reserve","compare"])]
        heap_stack: Vec<String>,
        /// Select the run regions of .data and .bss in an STM32 starter
        #[arg(long,num_args=2,value_names=["DATA","BSS"],conflicts_with_all=["region","reserve","compare","heap_stack"])]
        place: Vec<String>,
        /// Split a second writable region off the end of RAM
        #[arg(long,num_args=2,value_names=["NAME","LENGTH"],conflicts_with_all=["region","reserve","compare","heap_stack","place"])]
        split_ram: Vec<String>,
        /// Place an exact custom section in FLASH (constants) or RAM (uninitialized)
        #[arg(long,num_args=2,value_names=["NAME","REGION"],conflicts_with_all=["region","reserve","compare","heap_stack","place","split_ram"])]
        section: Vec<String>,
        /// Remove an existing custom placement rule
        #[arg(long,conflicts_with_all=["region","reserve","compare","heap_stack","place","split_ram","section"])]
        remove_section: Option<String>,
        /// Preview compiler, linker and export settings of a starter or a CubeMX project from a JSON object
        #[arg(long,value_name="JSON",conflicts_with_all=["region","reserve","compare","heap_stack","place","split_ram","section","remove_section"])]
        compiler: Option<String>,
        /// Keep a part of a region free, for a bootloader or settings. Its addresses follow
        #[arg(long,num_args=4,value_names=["REGION","NAME","SIZE","start|end"],conflicts_with_all=["address","region","reserve","compare","heap_stack","place","split_ram","section","remove_section","compiler"])]
        set_aside: Vec<String>,
        /// Give a region another size. What is kept free takes from the region beside it
        #[arg(long,num_args=2,value_names=["NAME","SIZE"],conflicts_with_all=["address","region","reserve","compare","heap_stack","place","split_ram","section","remove_section","compiler","set_aside"])]
        resize: Vec<String>,
        /// Remove a region that was kept free, and give its space to the region beside it
        #[arg(long,value_name="NAME",conflicts_with_all=["address","region","reserve","compare","heap_stack","place","split_ram","section","remove_section","compiler","set_aside","resize"])]
        give_back: Option<String>,
        /// Compare the output sections and memory regions with a newer .map file
        #[arg(long, conflicts_with = "region")]
        compare: Option<PathBuf>,
    },
    /// Show the flash and RAM of the built program by region, file and symbol
    Size {
        /// An ELF file with its linker map next to it. Default: the program of the project
        file: Option<PathBuf>,
        /// How many files and symbols to show, the largest first
        #[arg(long, value_name = "COUNT")]
        top: Option<usize>,
        /// Show the deepest path of calls and its stack instead. Arm Cortex-M and RISC-V
        #[arg(long)]
        stack: bool,
    },
    /// List the files that changed since the last commit, with their cost in flash and RAM
    Changes,
    /// Find the commit from which the program on the chip was built
    Identify,
    /// Show who did what to the chip lately: the window, the command line or an assistant
    Actions,
    /// Write the built program as HEX or BIN files, with a bootloader if it has one
    Export {
        /// Files that end in .hex or .bin. Existing ones are replaced. Default: export/<project>.hex
        files: Vec<PathBuf>,
        /// Byte between the parts of a BIN file
        #[arg(long, default_value = "00", value_parser = ["00", "FF"], ignore_case = true)]
        fill: String,
        /// An ELF or HEX file to convert. Default: the program of the project
        #[arg(long, value_name = "FILE")]
        program: Option<PathBuf>,
    },
    /// Look for mistakes in the source with clang-tidy, without a chip. Exits with 1 if it finds any
    Analyze {
        /// Check rules of MISRA C in place of it, with Cppcheck. Needs `misra --check on` once
        #[arg(long)]
        misra: bool,
        /// Source files. Default: all of the last build, without folders of vendors
        files: Vec<PathBuf>,
    },
    /// Show and choose the rules of MISRA C that `analyze --misra` checks
    Misra {
        /// Whether this project checks MISRA C at all. Off at first
        #[arg(long, value_name = "on|off", value_parser = switch)]
        check: Option<bool>,
        /// Begin again with the rules that find mistakes, or with all: essential or all
        #[arg(long)]
        profile: Option<String>,
        /// 2012, 2023 or 2025
        #[arg(long)]
        edition: Option<String>,
        /// Rules that shall count, such as 15.5
        #[arg(long, value_name = "RULE", num_args = 1..)]
        on: Vec<String>,
        /// Rules that shall not count, such as 8.7
        #[arg(long, value_name = "RULE", num_args = 1..)]
        off: Vec<String>,
    },
    /// Show what `build` runs, and how it calls the compiler and the linker. Builds nothing
    BuildPlan {
        /// Show the compiler call of files whose path contains this text
        file: Option<String>,
    },
    /// Read, search or compare binary images at file offsets
    Bytes {
        file: PathBuf,
        #[arg(long,default_value="0",value_parser=project::bytes::offset)]
        offset: u64,
        /// Find exact hexadecimal bytes from the offset
        #[arg(long, conflicts_with = "compare")]
        find: Option<String>,
        /// Compare the page with another binary file
        #[arg(long)]
        compare: Option<PathBuf>,
    },
    /// Inspect a CubeMX folder, import it, or generate its code again
    #[command(name = "cubemx")]
    CubeMx {
        /// Create blinkwright.toml if the detected chip matches this part number
        #[arg(long, value_name = "CHIP")]
        import: Option<String>,
        /// Let CubeMX write its files again. STM32CubeMX removes code outside of
        /// USER CODE, STM32CubeMX2 leaves files that you changed
        #[arg(long, conflicts_with_all = ["import", "open"])]
        generate: bool,
        /// Open the .ioc file in the window of STM32CubeMX
        #[arg(long, conflicts_with = "import")]
        open: bool,
    },
    /// Let programs use long paths on Windows, which compilers need in deep
    /// folders. Windows asks for the permission of an administrator
    AllowLongPaths,
    /// Show the version of ST's drivers in the project and those that ST has
    /// published, or change to another one
    Drivers {
        /// Such as 1.28.3. Can be newer or older. Build the project after it
        #[arg(long = "use", value_name = "VERSION")]
        version: Option<String>,
        /// The versions of a family such as F4, without a project
        #[arg(long, value_name = "NAME", conflicts_with = "version")]
        family: Option<String>,
        /// Install this version of the family for new projects, beside the others
        #[arg(long, value_name = "VERSION", requires = "family")]
        install: Option<String>,
    },
    /// Read a project of STM32CubeIDE, Keil or IAR, and show what an import writes
    Import {
        /// The project file, if there are several
        #[arg(long)]
        file: Option<String>,
        /// For example Debug. The first one without it
        #[arg(long)]
        configuration: Option<String>,
        /// The exact chip, if the project does not name it
        #[arg(long)]
        chip: Option<String>,
        /// Keil and IAR: keep building there, and only debug the program here
        #[arg(long)]
        debug_only: bool,
        /// Write the new files. Files that exist are never replaced
        #[arg(long)]
        write: bool,
    },
    /// List standalone project templates and required tools
    Starters {
        /// Find chips and boards of all manufacturers for `new --board`, by words such as
        /// "nucleo g071" or nrf54l15
        #[arg(long, value_name = "WORDS", conflicts_with_all = ["board", "chips", "hal", "zephyr", "samples"])]
        find: Option<String>,
        /// Find chips and boards for `new --chip`, by a part of the name such as G071
        #[arg(long, value_name = "NAME", conflicts_with = "board")]
        chips: Option<String>,
        /// Find STM32 chips and boards of ST for `new --board` with the HAL, by a part of the
        /// name such as G071 or DISCO
        #[arg(long, value_name = "NAME", conflicts_with_all = ["board", "chips", "zephyr", "samples"])]
        hal: Option<String>,
        /// Find boards for `new --zephyr-board`, by words such as nrf54l15 or Adafruit
        #[arg(long, value_name = "WORDS", conflicts_with_all = ["board", "chips"])]
        zephyr: Option<String>,
        /// Find samples of Zephyr and the nRF Connect SDK for `new --sample`, by
        /// words such as "bluetooth uart". Name your board with --for-board
        #[arg(long, value_name = "WORDS", conflicts_with_all = ["board", "chips", "zephyr"])]
        samples: Option<String>,
        /// Samples that name this board come first
        #[arg(long, value_name = "ID", default_value = "", requires = "samples")]
        for_board: String,
        /// Check local tools for this board without installing or running them
        #[arg(long)]
        board: Option<String>,
    },
    /// Create a new firmware project in a new child folder
    New {
        name: String,
        /// Name from `starters --find`, such as nucleo-g071rb, stm32g071rb-hal, pico or
        /// nrf54l15dk/nrf54l15/cpuapp
        #[arg(long, required_unless_present_any = ["chip", "sample"])]
        board: Option<String>,
        /// Copy a sample from `starters --samples`, for the board in --zephyr-board
        #[arg(long, value_name = "ID", requires = "zephyr_board", conflicts_with_all = [
            "board", "chip", "blink", "light", "probe", "release", "analyze", "optimization", "defines",
        ])]
        sample: Option<String>,
        /// Let STM32CubeMX or STM32CubeMX2 create it for a chip, such as STM32G071RB,
        /// or for a board of ST, such as NUCLEO-G071RB
        #[arg(long, conflicts_with_all = [
            "board", "zephyr_board", "blink", "light", "probe", "release", "analyze", "optimization", "defines",
        ])]
        chip: Option<String>,
        /// Board ID for the generic Zephyr starter
        #[arg(long, default_value = "")]
        zephyr_board: String,
        /// Which Zephyr builds it, such as ncs-3.4.3 or zephyr-4.5.1. Without it, the best
        /// one for the board
        #[arg(long, default_value = "", value_name = "VERSION", conflicts_with_all = ["chip", "sample"])]
        sdk: String,
        /// Another version of ST's drivers than the recommended one, such as 1.27.1. See
        /// `drivers --family`
        #[arg(long, default_value = "", value_name = "VERSION", conflicts_with_all = ["chip", "sample"])]
        drivers: String,
        /// Let the light of the Zephyr board blink. Without it the program is empty
        #[arg(long)]
        blink: bool,
        /// Pin of a light that blinks, such as PA5, for a chip or board with ST's HAL
        #[arg(long, default_value = "", value_name = "PIN")]
        light: String,
        /// STM32 debug probe (auto, stlink, jlink)
        #[arg(long, default_value = "")]
        probe: String,
        /// Select the release preset for an STM32 starter
        #[arg(long)]
        release: bool,
        /// Enable GCC static analysis for STM32 application code
        #[arg(long)]
        analyze: bool,
        /// Override STM32 compiler optimization, for example Os
        #[arg(long, default_value = "")]
        optimization: String,
        /// Add a preprocessor definition to both STM32 profiles
        #[arg(long = "define")]
        defines: Vec<String>,
        /// Also create a Git repository with a first commit
        #[arg(long)]
        git: bool,
    },
    /// Add a board of your own to a Zephyr project, and build for it from now on
    NewBoard {
        /// Small letters, digits and underscores, such as my_sensor
        name: String,
        /// Begin as a copy of a board, such as nrf52840dk/nrf52840
        #[arg(long, value_name = "ID", required_unless_present = "chip")]
        from: Option<String>,
        /// Begin with only a chip of Nordic, such as nRF52832_xxAA
        #[arg(long, conflicts_with = "from")]
        chip: Option<String>,
        /// One line that describes the board
        #[arg(long, default_value = "")]
        title: String,
        /// Only add it, and still build for the board of before
        #[arg(long)]
        keep_board: bool,
        #[command(flatten)]
        wiring: BoardWiring,
    },
    /// Show the versions of Zephyr and of the nRF Connect SDK, and which one
    /// builds this project
    Sdk {
        #[command(subcommand)]
        command: Option<SdkCommand>,
    },
    /// List what this project needs to be built, whichever tool made it, and
    /// what of it is missing
    Needs {
        /// Install what is missing
        #[arg(long)]
        install: bool,
        /// Accept the licence of STM32CubeProgrammer
        #[arg(long, alias = "accept-license", requires = "install")]
        accept_licence: bool,
    },
    /// Check the project's saved build tools, save them or keep a local offline copy
    Lock {
        #[arg(value_enum, default_value = "check")]
        action: LockAction,
    },
    /// Save a selected package outside the IDE or install it without a network
    Archives {
        #[command(subcommand)]
        command: Option<ArchiveCommand>,
    },
    /// Show installed packages and SDKs with their size on the disk
    Packages {
        #[command(subcommand)]
        command: Option<PackagesCommand>,
    },
    /// Look for a newer version of Blinkwright
    Update {
        /// Download and install it. All windows must be closed for that
        #[arg(long)]
        install: bool,
    },
    /// Write the project file: which chip, and how to reach it
    Init {
        /// For example STM32F407VG. Found in the project files otherwise
        #[arg(long)]
        chip: Option<String>,
        /// For Zephyr, an entry of `boards`
        #[arg(long)]
        board: Option<String>,
        /// `auto`, `emulator`, `jlink`, `stlink` or an entry of `probes`
        #[arg(long)]
        probe: Option<String>,
        #[arg(long)]
        interface: Option<Interface>,
        #[arg(long, value_name = "KHZ")]
        speed: Option<u32>,
        /// Serial port of the board: `auto` or an entry of `ports`
        #[arg(long)]
        port: Option<String>,
        /// Speed of the text on this port
        #[arg(long)]
        baud: Option<u32>,
        /// Data bits, parity and stop bits, such as 7E1
        #[arg(long)]
        format: Option<String>,
        /// The command that builds the project, if it is not found by itself
        #[arg(long, value_name = "COMMAND")]
        build: Option<String>,
        /// The ELF file that the build makes, seen from the project folder
        #[arg(long, value_name = "FILE")]
        program: Option<String>,
    },
    /// Find mistakes in prj.conf and in the overlays of a Zephyr project,
    /// without a build. The project must have been built once
    CheckZephyr,
    /// Check which programs are installed
    Doctor,
    /// List the connected debug probes
    Probes,
    /// Find out which boards and chips are connected, also without a project.
    /// Only reads, so their programs go on
    #[command(name = "find-target")]
    FindTarget,
    /// List the chips whose name contains a text
    Chips {
        text: Option<String>,
        /// Show which catalogs contain each name
        #[arg(long)]
        sources: bool,
    },
    /// Show the options of a Zephyr or ESP-IDF project: those that it sets, or
    /// all that contain the words
    #[command(args_conflicts_with_subcommands = true)]
    Config {
        words: Vec<String>,
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
    /// Show the devicetree of a Zephyr project: the devices that are on, or all
    /// that contain the words, with their pins and settings
    #[command(args_conflicts_with_subcommands = true)]
    Devices {
        words: Vec<String>,
        #[command(subcommand)]
        command: Option<DevicesCommand>,
    },
    /// Show how the flash of a Zephyr project is divided, or change it
    Partitions {
        #[command(subcommand)]
        command: Option<PartitionsCommand>,
    },
    /// Show the programs that a Zephyr build made: the bootloader, those for
    /// other cores, and who can sign an update
    Images {
        #[command(subcommand)]
        command: Option<ImagesCommand>,
    },
    /// Show the tests of a Zephyr project, make a first one, or run them
    Tests {
        #[command(subcommand)]
        command: Option<TestsCommand>,
    },
    /// List ST's loaders for a flash memory beside the chip of the project
    Loaders,
    /// List the boards of Zephyr whose name contains a text
    Boards { text: Option<String> },
    /// List the serial ports
    Ports,

    /// Download missing tools: the official packages of the compiler, CMake,
    /// Ninja, clangd, STM32CubeProgrammer, ST's drivers and the Pico SDK, for your user only
    Install {
        /// Install what is missing for a chip or board of `starters --find`, then check again
        #[arg(long, conflicts_with = "tools")]
        board: Option<String>,
        /// Accept the licence of STM32CubeProgrammer or the ST-LINK server, which is shown without this
        #[arg(long, alias = "accept-license")]
        accept_licence: bool,
        /// All missing ones without this or --board
        tools: Vec<Download>,
    },
    /// Explain how to work with Blinkwright, one topic at a time. Written for AI
    /// assistants, and useful for people too
    Guide {
        /// Such as crash. All topics without this
        topic: Option<String>,
    },
    /// Show whether AI assistants know Blinkwright, and teach them with a skill
    Skill {
        #[command(subcommand)]
        command: Option<SkillCommand>,
    },
    /// Let every terminal of this Mac find the command `blinkwright`. macOS may ask
    /// for your password
    AddToPath,
    /// Give an AI assistant tools for this project, over MCP. The assistant
    /// starts this command itself
    Mcp {
        /// What the assistant may do. Each level includes the ones before
        #[arg(long, value_name = "LEVEL", default_value = "observe")]
        allow: Level,
    },

    /// Build the project
    Build,
    /// Cancel the current project build or tests, leaving any flash operation alone
    CancelBuild,
    /// Build, write the program to the chip and stop at `main`
    Debug {
        /// Write the program that is there already
        #[arg(long)]
        no_build: bool,
    },
    /// Build, write the program to the chip and start it, without debugging.
    /// An ESP32 needs only its serial port for this
    Flash {
        /// Write the program that is there already
        #[arg(long)]
        no_build: bool,
    },
    /// Erase the whole flash of an STM32, a Nordic chip or an ESP32. This also unlocks the first two. Shows what is lost, and does it only with --confirm
    Erase {
        /// The name of the chip, such as STM32F446RE
        #[arg(long, value_name = "CHIP")]
        confirm: Option<String>,
    },
    /// Connect to the chip without disturbing its program
    Attach,
    /// Give the chip back. Its program continues
    Detach,
    /// Show what the chip does
    Status,
    /// Keep all that is known about a halted chip in a file, or look at it later
    State {
        #[command(subcommand)]
        action: StateAction,
    },

    /// Let the program run
    Run {
        /// Wait until it stops again
        #[arg(long)]
        wait: bool,
        /// Give up after this time. The program then still runs, and the command fails
        #[arg(long, requires = "wait")]
        seconds: Option<f64>,
    },
    /// Stop the program
    Halt,
    /// Run to the next line
    Step {
        #[arg(default_value = "over")]
        kind: StepKind,
    },
    /// Run to a line, for example `src/main.c:42`
    RunTo {
        place: String,
        /// Give up after this time. The program then still runs, and the command fails
        #[arg(long)]
        seconds: Option<f64>,
    },
    /// Start the program again
    Reset {
        /// Wait before the first instruction
        #[arg(long)]
        halt: bool,
        /// Name the exact line if the program crashes at a wrong write. It runs a little
        /// slower until the next reset. Only for a Cortex-M3 or M4
        #[arg(long)]
        exact: bool,
    },

    /// Stop or print at lines, and when variables change
    #[command(subcommand)]
    Break(Break),

    /// Test the debugger on the connected board, function by function. Replaces
    /// the program on the chip
    TestBoard {
        /// Use the program that is built already
        #[arg(long)]
        no_build: bool,
        /// Add the result to this file, `hardware.toml` of Blinkwright
        #[arg(long, requires_all = ["setup", "board"])]
        record: Option<PathBuf>,
        /// The name of the chip and probe in that file, for example stm32-jlink
        #[arg(long, requires = "record")]
        setup: Option<String>,
        /// The name printed on the board
        #[arg(long, requires = "record")]
        board: Option<String>,
    },
    /// Keep the radio and all interrupts alive while the program waits at a
    /// breakpoint, or not. For a J-Link and a Cortex-M3 or larger
    Radio {
        /// `on` or `off`
        #[arg(action = clap::ArgAction::Set, value_parser = clap::builder::BoolishValueParser::new())]
        on: bool,
    },
    /// Let the program run and show where its time goes: functions, interrupts
    /// and sleep. Needs the SWO pin
    Timing {
        #[arg(long, default_value_t = 2.0)]
        seconds: f64,
    },

    /// Let the program run and show each access to some variables: when, the
    /// value and, for writing, which line did it. Needs the SWO pin
    Accesses {
        /// Up to four, for example `motor.duty`
        #[arg(required = true)]
        expressions: Vec<String>,
        #[arg(long, default_value = "write")]
        on: Access,
        #[arg(long, default_value_t = 1.0)]
        seconds: f64,
        /// How many of the last ones to show
        #[arg(long, default_value_t = 100)]
        most: u32,
    },

    /// Let the program run and show what happens when: interrupts, tasks,
    /// messages and what is written to some variables. Needs the SWO pin
    Timeline {
        /// Up to four, or three if the program has an operating system
        expressions: Vec<String>,
        #[arg(long, default_value_t = 1.0)]
        seconds: f64,
        /// How many of the last events to show
        #[arg(long, default_value_t = 100)]
        most: usize,
    },

    /// Show the threads of FreeRTOS, Zephyr or ThreadX with their stacks, or look at
    /// another one
    Threads {
        /// Name or address of the thread that `stack`, `locals`, `get` and
        /// `registers` look at, until the program runs. `running` for the
        /// first one again
        select: Option<String>,
    },
    /// Show where each core of the chip stands, or look at another one
    Cores {
        /// Number of the core that `stack`, `locals`, `get`, `registers` and
        /// `step` mean from now on. It can change when the program stops: then
        /// it is the one that stopped first
        select: Option<u32>,
    },
    /// Show the queues, semaphores, mutexes and timers of FreeRTOS, Zephyr or ThreadX,
    /// and who waits for them
    Objects,
    /// Show the memory taken with malloc or pvPortMalloc: how full the heap is,
    /// who has each block, and whether the program has damaged it
    Heap,
    /// Show the option bytes and the protection of an STM32
    Options {
        #[command(subcommand)]
        command: Option<OptionsCommand>,
    },
    /// Show the active functions
    Stack {
        /// Show how many bytes of the stack are in use instead
        #[arg(long = "use")]
        usage: bool,
        /// Begin to measure the highest use, which `--use` shows later. Fills
        /// the free part of the stack with a pattern
        #[arg(long, conflicts_with = "usage")]
        measure: bool,
    },
    /// Show the instructions of a function, mixed with the source
    Assembly {
        /// A function or an address. The place where the program stands
        /// without this
        #[arg(default_value = "")]
        place: String,
    },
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
    /// Show the text that the program sends over a serial port, with the places
    /// in the source for addresses in it. Lines that you type go to the program
    Serial {
        /// An entry of `ports`. The one of the project file without this
        #[arg(long)]
        port: Option<String>,
        /// The speed. The one of the project file without this
        #[arg(long)]
        baud: Option<u32>,
        /// Data bits, parity and stop bits, such as 7E1. The one of the project file without this
        #[arg(long)]
        format: Option<String>,
        /// Start an ESP32 again first, to see everything
        #[arg(long)]
        reset: bool,
        /// End after this time
        #[arg(long)]
        seconds: Option<f64>,
        /// Only close the port, also if the window or an assistant has opened it, so that
        /// other programs can use it
        #[arg(long, conflicts_with_all = ["port", "baud", "format", "reset", "seconds"])]
        close: bool,
    },
    /// Show the text that the program sends over RTT, and messages of breakpoints
    Log {
        /// Send this line to the program over RTT first
        #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
        send: Option<String>,
        /// End after this time
        #[arg(long)]
        seconds: Option<f64>,
    },
}

#[derive(Subcommand)]
pub enum OptionsCommand {
    /// Change option bytes of an STM32 with ST's program. Shows first what
    /// would happen
    Set {
        /// For example `BOR_LEV=0`
        #[arg(required = true, value_name = "NAME=VALUE", value_parser = option_change)]
        changes: Vec<api::OptionChange>,
        /// The code that the same command shows without this
        #[arg(long, value_name = "CODE")]
        confirm: Option<String>,
        /// Needed too if the chip erases its whole flash
        #[arg(long, requires = "confirm")]
        erase: bool,
    },
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Change options, and show what else changes with them
    Set {
        /// For example `SHELL=y` or `MAIN_STACK_SIZE=2048`
        #[arg(required = true, value_name = "NAME=VALUE", value_parser = config_change)]
        changes: Vec<api::ConfigChange>,
        /// Only show what would change
        #[arg(long = "try")]
        only_try: bool,
    },
}

#[derive(Subcommand)]
pub enum DevicesCommand {
    /// Find sensors and other parts for I2C and SPI that Zephyr has a driver for
    Find {
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Connect a part to a bus of the board, in the overlay of the project
    Add {
        /// For example `bosch,bme280`
        part: String,
        /// The bus, for example `i2c0`
        #[arg(long)]
        on: String,
        /// The address on I2C, or the number of the select pin on SPI
        #[arg(long, value_parser = number)]
        at: u32,
        /// A new select pin for SPI, for example `P0.21` or `PA4`
        #[arg(long, default_value = "")]
        select: String,
        /// Its name in the program. Made from the part without this
        #[arg(long, default_value = "")]
        name: String,
        /// What the driver needs, for example `spi-max-frequency=1000000`
        #[arg(long = "set", value_name = "PROPERTY=VALUE", value_parser = new_property)]
        properties: Vec<api::NewProperty>,
        /// Only show whether it is possible
        #[arg(long = "try")]
        only_try: bool,
    },
    /// Change devices in the overlay of the project
    Set {
        /// For example `spi1.status=okay`, `uart0.current-speed=9600` or
        /// `uart0.pin:UART_TX=P0.11`
        #[arg(required = true, value_name = "DEVICE.PROPERTY=VALUE", value_parser = device_change)]
        changes: Vec<api::DeviceChange>,
        /// Only show whether it is possible
        #[arg(long = "try")]
        only_try: bool,
    },
}

#[derive(Subcommand)]
pub enum PartitionsCommand {
    /// Change the size. The slots for the program share what is left
    Set {
        /// For example `storage=64K`. With an address, nothing else moves:
        /// `storage=64K@0x16d000`
        #[arg(required = true, value_name = "NAME=SIZE[@ADDRESS]", value_parser = partition_size)]
        changes: Vec<api::PartitionChange>,
        /// Only show the result
        #[arg(long = "try")]
        only_try: bool,
    },
    /// Make room for a new partition
    Add {
        /// Such as `files`
        name: String,
        /// Such as `100K`
        #[arg(value_parser = size)]
        size: u64,
        /// Another memory than the flash with the program
        #[arg(long, default_value = "")]
        memory: String,
        /// Only show the result
        #[arg(long = "try")]
        only_try: bool,
    },
    /// Give the room of a partition to the program
    Remove {
        name: String,
        /// Only show the result
        #[arg(long = "try")]
        only_try: bool,
    },
    /// Divide an empty flash for a bootloader, two versions of the program and settings
    Divide {
        /// Another memory than the flash with the program
        #[arg(long, default_value = "")]
        memory: String,
        /// Only show the result
        #[arg(long = "try")]
        only_try: bool,
    },
    /// Go back to the partitions of the board
    Reset {
        /// Only show the result
        #[arg(long = "try")]
        only_try: bool,
    },
}

impl PartitionsCommand {
    /// The changes, and whether to only try them.
    pub fn changes(self) -> (Vec<api::PartitionChange>, bool) {
        use api::PartitionChange as Change;
        match self {
            Self::Set { changes, only_try } => (changes, only_try),
            Self::Add {
                name,
                size,
                memory,
                only_try,
            } => (vec![Change::Add { memory, name, size }], only_try),
            Self::Remove { name, only_try } => (vec![Change::Remove { name }], only_try),
            Self::Divide { memory, only_try } => (vec![Change::Divide { memory }], only_try),
            Self::Reset { only_try } => (vec![Change::Reset {}], only_try),
        }
    }
}

fn size(text: &str) -> Result<u64, String> {
    project::linker::arrange::size(text)
}

fn partition_size(text: &str) -> Result<api::PartitionChange, String> {
    let (name, value) = text.split_once('=').ok_or("write NAME=SIZE")?;
    let name = name.trim().to_owned();
    Ok(match value.split_once('@') {
        Some((length, offset)) => api::PartitionChange::Place {
            name,
            offset: size(offset)?,
            size: size(length)?,
        },
        None => api::PartitionChange::Resize {
            name,
            size: size(value)?,
        },
    })
}

fn number(text: &str) -> Result<u32, String> {
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    let number = match hex {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => text.parse(),
    };
    number.map_err(|_| format!("`{text}` is not a number"))
}

fn new_property(text: &str) -> Result<api::NewProperty, String> {
    let (name, value) = text.split_once('=').ok_or("write PROPERTY=VALUE")?;
    Ok(api::NewProperty {
        name: name.trim().into(),
        value: value.trim().trim_matches('"').into(),
    })
}

fn device_change(text: &str) -> Result<api::DeviceChange, String> {
    let (name, value) = text.split_once('=').ok_or("write DEVICE.PROPERTY=VALUE")?;
    let (device, property) = name.rsplit_once('.').ok_or("write DEVICE.PROPERTY=VALUE")?;
    Ok(api::DeviceChange {
        device: device.trim().into(),
        property: property.trim().into(),
        value: value.trim().trim_matches('"').into(),
    })
}

fn config_change(text: &str) -> Result<api::ConfigChange, String> {
    let (name, value) = text.split_once('=').ok_or("write NAME=VALUE")?;
    let name = name.trim();
    Ok(api::ConfigChange {
        name: name.strip_prefix("CONFIG_").unwrap_or(name).to_owned(),
        value: value.trim().trim_matches('"').to_owned(),
    })
}

fn option_change(text: &str) -> Result<api::OptionChange, String> {
    let (name, value) = text.split_once('=').ok_or("write NAME=VALUE")?;
    let value = value.trim();
    let hex = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"));
    let number = match hex {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => value.parse(),
    };
    Ok(api::OptionChange {
        name: name.trim().to_owned(),
        value: number.map_err(|_| format!("`{value}` is not a number"))?,
    })
}

#[derive(Subcommand)]
pub enum Break {
    /// Stop at a line, for example `src/main.c:42`
    Add {
        #[arg(required = true)]
        places: Vec<String>,
        #[command(flatten)]
        rule: Rule,
    },
    /// Stop when the program uses a variable, for example `motor.duty`
    Data {
        expression: String,
        #[arg(long, default_value = "change")]
        on: Access,
        #[command(flatten)]
        rule: Rule,
    },
    /// Remove lines or variables
    Remove {
        #[arg(required = true)]
        places: Vec<String>,
    },
    List,
    /// Remove all
    Clear,
}

/// When a breakpoint does something, and what. The program stands still for a
/// moment each time.
#[derive(Args)]
pub struct Rule {
    /// Only when this is true, for example `motor.duty > 0.9`
    #[arg(long = "if", value_name = "CONDITION", default_value = "")]
    pub condition: String,
    /// Pass so many times first
    #[arg(long, value_name = "TIMES", default_value_t = 0)]
    pub skip: u32,
    /// Print a text and go on, for example "speed {motor.speed_rpm}"
    #[arg(long = "print", value_name = "TEXT", default_value = "")]
    pub message: String,
}

impl From<Rule> for api::Rule {
    fn from(rule: Rule) -> Self {
        Self {
            condition: rule.condition,
            skip: rule.skip,
            message: rule.message,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Access {
    /// Writing another value
    Change,
    Write,
    Read,
    /// Reading and writing
    Any,
}

impl From<Access> for api::Access {
    fn from(access: Access) -> Self {
        match access {
            Access::Change => Self::Change,
            Access::Write => Self::Write,
            Access::Read => Self::Read,
            Access::Any => Self::Any,
        }
    }
}

/// A number such as 256 or 0x100.
fn length(text: &str) -> Result<u32, String> {
    let number = match text.strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => text.parse(),
    };
    number.map_err(|_| "this is not a number of bytes, such as 256 or 0x100".into())
}

#[derive(Subcommand)]
pub enum MemoryCommand {
    Read {
        /// A number or an expression, for example 0x20000000 or `&motor`
        address: String,
        #[arg(default_value = "64", value_parser = length)]
        length: u32,
        /// Write the bytes to a file
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Show memory as the variables in it, down to members and elements
    Variables {
        /// A number or an expression, for example 0x20000000 or `&motor`
        address: String,
        #[arg(default_value = "64", value_parser = length)]
        length: u32,
        #[arg(long, value_enum, default_value = "automatic")]
        format: Format,
    },
    Write {
        address: String,
        /// Hexadecimal bytes, for example 01A0
        data: String,
    },
    /// Search for bytes
    Find {
        address: String,
        /// Number of bytes to search in
        #[arg(value_parser = length)]
        length: u32,
        /// Hexadecimal bytes, for example 01A0
        data: String,
    },
    /// Write the same bytes again and again
    Fill {
        address: String,
        /// Number of bytes to write
        #[arg(value_parser = length)]
        length: u32,
        #[arg(default_value = "00")]
        data: String,
    },
    /// Compare the flash with the compiled program, or any memory with a file
    /// that `read --output` has written
    Compare {
        #[arg(requires = "file")]
        address: Option<String>,
        file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum PeripheralCommand {
    /// List the peripherals of the chip
    List,
    /// Read `GPIOA`, or one register such as `GPIOA.ODR` with its fields
    Read { path: String },
    /// Find registers by a part of their name or description
    Find { text: String },
    /// Say what code such as `TIM2->CR1` or `TIM_CR1_CEN` means
    Explain { code: String },
    /// Change a register or a field, for example `GPIOA.ODR.ODR5` to 1
    Write { path: String, value: String },
}

fn switch(text: &str) -> Result<bool, String> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("write on or off".into()),
    }
}

#[derive(Subcommand)]
pub enum SdkCommand {
    /// Build this project with a version from now on
    Use {
        /// Such as ncs-2.9.2 or zephyr-4.5.1, or `auto` for any
        version: String,
    },
    /// Install a version of the nRF Connect SDK or of Zephyr beside the others
    Install {
        /// Such as ncs-2.9.2 or zephyr-4.4.3
        version: String,
    },
}

#[derive(Subcommand)]
pub enum SkillCommand {
    /// Write it into the folders of your user where assistants look for skills
    Install {
        /// Also replace one that you or another program has changed
        #[arg(long)]
        replace: bool,
    },
    /// Delete it there, unless somebody has changed it
    Remove,
}

#[derive(Subcommand)]
pub enum PackagesCommand {
    /// Delete one that Blinkwright has installed
    Remove {
        /// The first column of `packages`, such as ncs-2.9.2
        id: String,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Download {
    /// Arm GNU compiler
    Compiler,
    /// Arm's compiler with LLVM. Only installed if it is named here
    Llvm,
    Cmake,
    Ninja,
    Clangd,
    /// STM32CubeProgrammer. Its licence must be accepted
    StProgrammer,
    /// ST's program that lets several programs use one ST-LINK. Its licence must be accepted. Only installed if it is named here
    StlinkServer,
    /// ST's drivers for the STM32F0. Only installed if it is named here
    CubeF0,
    /// ST's drivers for the STM32F4. Only installed if it is named here
    CubeF4,
    /// The same for the STM32C0
    CubeC0,
    /// The same for the STM32F1
    CubeF1,
    /// The same for the STM32F2
    CubeF2,
    /// The same for the STM32F3
    CubeF3,
    /// The same for the STM32F7
    CubeF7,
    /// The same for the STM32G0
    CubeG0,
    /// The same for the STM32G4
    CubeG4,
    /// The same for the STM32H5
    CubeH5,
    /// The same for the STM32H7
    CubeH7,
    /// The same for the STM32H7RS
    CubeH7rs,
    /// The same for the STM32L0
    CubeL0,
    /// The same for the STM32L1
    CubeL1,
    /// The same for the STM32L4
    CubeL4,
    /// The same for the STM32L5
    CubeL5,
    /// The same for the STM32U0
    CubeU0,
    /// The same for the STM32U3
    CubeU3,
    /// The same for the STM32U5
    CubeU5,
    /// The same for the STM32WB
    CubeWb,
    /// The same for the STM32WBA
    CubeWba,
    /// The same for the STM32WL
    CubeWl,
    /// The SDK of the Raspberry Pi Pico. Only installed if it is named here
    PicoSdk,
    /// picotool and pioasm, which the Pico SDK builds with. Only installed if it or the SDK is named here
    PicoTools,
    /// Zephyr with Nordic's drivers and a compiler. Only installed if it is named here
    Zephyr,
    /// Zephyr's own compilers for Arm and RISC-V, which the small core of an nRF54 needs. Only installed if it is named here
    ZephyrCompilers,
    /// ESP-IDF with its compilers. Only installed if it is named here
    EspIdf,
    /// Espressif's emulator for ESP-IDF, on Linux. The system may ask for your password
    EspEmulator,
    /// Lets you use ST-LINK and ESP32 boards on Linux. The system asks for your password
    ProbeRules,
}

impl From<Download> for tools::Tool {
    fn from(download: Download) -> Self {
        match download {
            Download::Compiler => Self::Compiler,
            Download::Llvm => Self::Llvm,
            Download::Cmake => Self::Cmake,
            Download::Ninja => Self::Ninja,
            Download::Clangd => Self::Clangd,
            Download::StProgrammer => Self::StProgrammer,
            Download::StlinkServer => Self::StlinkServer,
            Download::CubeF0 => Self::CubeF0,
            Download::CubeF4 => Self::CubeF4,
            Download::CubeC0 => Self::CubeC0,
            Download::CubeF1 => Self::CubeF1,
            Download::CubeF2 => Self::CubeF2,
            Download::CubeF3 => Self::CubeF3,
            Download::CubeF7 => Self::CubeF7,
            Download::CubeG0 => Self::CubeG0,
            Download::CubeG4 => Self::CubeG4,
            Download::CubeH5 => Self::CubeH5,
            Download::CubeH7 => Self::CubeH7,
            Download::CubeH7rs => Self::CubeH7rs,
            Download::CubeL0 => Self::CubeL0,
            Download::CubeL1 => Self::CubeL1,
            Download::CubeL4 => Self::CubeL4,
            Download::CubeL5 => Self::CubeL5,
            Download::CubeU0 => Self::CubeU0,
            Download::CubeU3 => Self::CubeU3,
            Download::CubeU5 => Self::CubeU5,
            Download::CubeWb => Self::CubeWb,
            Download::CubeWba => Self::CubeWba,
            Download::CubeWl => Self::CubeWl,
            Download::PicoSdk => Self::PicoSdk,
            Download::PicoTools => Self::PicoTools,
            Download::Zephyr => Self::Zephyr,
            Download::ZephyrCompilers => Self::ZephyrCompilers,
            Download::EspIdf => Self::EspIdf,
            Download::EspEmulator => Self::EspEmulator,
            Download::ProbeRules => Self::ProbeRules,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Level {
    /// Read variables, memory, registers and the log
    Observe,
    /// Also build, halt, step, reset and set breakpoints
    Control,
    /// Also write variables, memory and flash, create projects and install managed starter tools
    Modify,
}

impl From<Level> for mcp::Level {
    fn from(level: Level) -> Self {
        match level {
            Level::Observe => Self::Observe,
            Level::Control => Self::Control,
            Level::Modify => Self::Modify,
        }
    }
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
    use std::collections::BTreeSet;

    use clap::CommandFactory as _;

    use super::Arguments;

    #[test]
    fn commands_are_consistent() {
        Arguments::command().debug_assert();
    }

    #[test]
    fn every_command_stands_in_the_documents() {
        let page = include_str!("../../../docs/commands.md").replace("\r\n", "\n");
        let (_, list) = page.split_once("\n## Command line\n").unwrap();
        let list = list.split("```").nth(1).unwrap();
        let named: BTreeSet<_> = list
            .lines()
            .filter_map(|line| line.strip_prefix("blinkwright "))
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        let all = Arguments::command();
        let real: BTreeSet<_> = all
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(|command| command.get_name())
            .collect();
        assert_eq!(named, real, "the list in docs/commands.md");
    }
}

#[derive(Subcommand)]
pub enum ImagesCommand {
    /// Make a key of your own that signs updates. Never replaces one
    NewKey,
    /// Add what a program needs to take updates to the options of the project:
    /// the bootloader MCUboot, and MCUmgr over the serial port
    Prepare {
        /// Over Bluetooth instead. The program must already use it
        #[arg(long)]
        bluetooth: bool,
    },
    /// Show the devices that are near over Bluetooth
    Nearby,
    /// Send the update of the last build to a running device over its serial
    /// port or Bluetooth, start it, and look whether it runs
    Send {
        #[command(flatten)]
        port: DevicePort,
        /// Another file than that of the last build
        #[arg(long)]
        file: Option<PathBuf>,
        /// Only until the next restart. Then the old program is back
        #[arg(long = "try")]
        on_trial: bool,
    },
    /// Show the programs that a running device has
    Device {
        #[command(flatten)]
        port: DevicePort,
        /// Keep the program that runs, so the bootloader does not go back
        #[arg(long)]
        keep: bool,
    },
}

#[derive(clap::Args)]
pub struct DevicePort {
    /// The serial port. Without it, that of the project or the only one on USB
    #[arg(long)]
    pub port: Option<String>,
    /// The name or the number of a device over Bluetooth, as `images nearby` shows it
    #[arg(long, value_name = "DEVICE", conflicts_with_all = ["port", "baud"])]
    pub bluetooth: Option<String>,
    /// Bits per second. Without it, those of the project
    #[arg(long)]
    pub baud: Option<u32>,
}

impl DevicePort {
    pub fn name(&self) -> String {
        match &self.bluetooth {
            Some(device) => format!("bluetooth:{device}"),
            None => self.port.clone().unwrap_or_default(),
        }
    }
}

#[derive(Subcommand)]
pub enum TestsCommand {
    /// Write a small test into tests/first, to begin with. Never replaces a file
    New,
    /// Build and run the tests on an emulated board. Fails if one fails, and
    /// also if none ran
    Run {
        /// Zephyr's name of the board. Without it, that of the project if it is
        /// emulated, or the emulated one that is most like it
        #[arg(long)]
        board: Option<String>,
        /// Run them on the connected board of the project. Each test replaces
        /// the program on it
        #[arg(long)]
        device: bool,
        /// The serial port of this board. Without it, that of the project
        #[arg(long, requires = "device")]
        port: Option<String>,
        /// Names of tests, such as app.first. All without this
        tests: Vec<String>,
    },
}

#[derive(Subcommand)]
pub enum ProfilesAction {
    /// A new build of a Zephyr project beside the others, in its own folder
    Add {
        /// Such as release
        name: String,
        /// Zephyr's name of the board, if it is another one
        #[arg(long, default_value = "")]
        board: String,
        /// The options it begins with, in a file of its own
        #[arg(long, value_enum, default_value = "same")]
        kind: ProfileKind,
    },
    /// Build this one from now on. `standard` is the one without a profile
    Use { name: String },
    /// Remove a profile of Zephyr with what it built
    Remove { name: String },
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum ProfileKind {
    /// The options of the project
    Same,
    /// Small and fast, without checks
    Release,
    /// Easy to debug, with checks
    Debug,
}

#[derive(Subcommand)]
pub enum StateAction {
    /// Write registers, memory, peripherals and the program to a file
    Save { file: PathBuf },
    /// Open such a file in place of the chip. `detach` ends it
    Open { file: PathBuf },
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum LockAction {
    Check,
    Save,
    Cache,
    Restore,
    Pause,
    Resume,
}

#[derive(Subcommand)]
pub enum ArchiveCommand {
    /// Download the named archive without installing it
    Save { id: String, folder: PathBuf },
    /// Verify a saved package without downloading anything
    Check { id: String, folder: PathBuf },
    /// Install a missing package only from the chosen folder
    Install { id: String, folder: PathBuf },
}
