//! Minimal binding to the J-Link library.

use std::{
    env,
    ffi::{CStr, c_char, c_int, c_schar, c_void},
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

use probe::{Error, Register, Result};
use tools::Tool;

use crate::driver::c_string;

#[repr(C)]
#[derive(Default)]
pub struct HwStatus {
    pub voltage_mv: u16,
    pins: [u8; 6],
}

type Plain = unsafe extern "C" fn() -> c_int;
/// Some functions return a single byte, where a negative value is an error.
type PlainChar = unsafe extern "C" fn() -> c_schar;
type WithIntToU32 = unsafe extern "C" fn(c_int) -> u32;
type PlainVoid = unsafe extern "C" fn();
type WithU32 = unsafe extern "C" fn(u32) -> c_int;
type SetU32 = unsafe extern "C" fn(u32);
type WithInt = unsafe extern "C" fn(c_int) -> c_int;
type OpenEx = unsafe extern "C" fn(*const c_void, *const c_void) -> *const c_char;
type ExecCommand = unsafe extern "C" fn(*const c_char, *mut c_char, c_int) -> c_int;
type ReadMem = unsafe extern "C" fn(u32, u32, *mut c_void) -> c_int;
type WriteMem = unsafe extern "C" fn(u32, u32, *const c_void) -> c_int;
type ReadMemU32 = unsafe extern "C" fn(u32, u32, *mut u32, *mut u8) -> c_int;
type WriteReg = unsafe extern "C" fn(c_int, u32) -> c_int;
type SetBreakpoint = unsafe extern "C" fn(u32, u32) -> c_int;
type DownloadFile = unsafe extern "C" fn(*const c_char, u32) -> c_int;
type GetDevice = unsafe extern "C" fn(c_int, *mut DeviceInfo) -> c_int;
type GetHwStatus = unsafe extern "C" fn(*mut HwStatus) -> c_int;

/// What the library knows about a chip.
#[repr(C)]
struct DeviceInfo {
    size: u32,
    name: *const c_char,
    core_id: u32,
    flash: u32,
    ram: u32,
    endian: c_char,
    flash_size: u32,
    ram_size: u32,
    maker: *const c_char,
    flash_areas: [u32; 64],
    ram_areas: [u32; 64],
    core: u32,
    /// Newer libraries may have more.
    rest: [u64; 128],
}

/// A chip that the library can reach.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Chip {
    pub name: String,
    pub maker: String,
    /// The debugger knows its core: a Cortex-M.
    pub is_supported: bool,
}

/// SEGGER's number of a register. It is that of Arm only up to `psp`. A wrong
/// one reads something else, such as the counter of cycles, without an error.
fn number(register: Register) -> c_int {
    const FPSCR: c_int = 32;
    const S0: c_int = 33;
    match register.0 {
        0x21 => FPSCR,
        float @ 0x40..=0x5F => S0 + c_int::from(float - 0x40),
        other => other.into(),
    }
}

/// SEGGER's numbers for M1, M3, M0, M23, and for M4 to M85.
fn is_cortex_m(core: u32) -> bool {
    matches!(core >> 24, 0x01 | 0x03 | 0x06 | 0x0E)
}

type Dialog = unsafe extern "C" fn(*const c_char, *const c_char, u32) -> c_int;
type GetText = unsafe extern "C" fn(*mut c_char, c_int);
type GetFirmwareFor = unsafe extern "C" fn(*const c_char, *mut c_char, c_int) -> c_int;
type SetDialog = unsafe extern "C" fn(Dialog) -> c_int;
type Configure = unsafe extern "C" fn(*const c_char) -> c_int;
type ReadPort = unsafe extern "C" fn(u8, u8, *mut u32) -> c_int;
type WritePort = unsafe extern "C" fn(u8, u8, u32) -> c_int;

const YES: c_int = 1;
const NO: c_int = 2;

/// Whether the library asked to erase a locked chip since it was opened. Each
/// process opens one probe.
static WAS_ASKED: AtomicBool = AtomicBool::new(false);

extern "C" fn keep_locked(_: *const c_char, _: *const c_char, _: u32) -> c_int {
    WAS_ASKED.store(true, Ordering::Relaxed);
    NO
}

extern "C" fn erase_and_unlock(_: *const c_char, _: *const c_char, _: u32) -> c_int {
    YES
}

/// The two sets of registers behind the wires of a CoreSight chip.
#[derive(Clone, Copy)]
pub enum Port {
    Debug = 0,
    Access = 1,
}

type StoreBits = unsafe extern "C" fn(*const u8, *const u8, u32) -> c_int;
type GetBits = unsafe extern "C" fn(c_int) -> u32;
type SwoControl = unsafe extern "C" fn(u32, *mut c_void) -> c_int;
type SwoRead = unsafe extern "C" fn(*mut u8, u32, *mut u32);

const SWO_START: u32 = 0;
const SWO_STOP: u32 = 1;
const SWO_FLUSH: u32 = 2;
const SWO_SPEEDS: u32 = 3;
/// The signal of a serial port, which all models understand.
const SWO_UART: u32 = 0;

#[repr(C)]
struct SwoStart {
    size: u32,
    interface: u32,
    speed: u32,
}

/// The speeds that a model can receive: a clock, and its dividers.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SwoSpeeds {
    size: u32,
    interface: u32,
    base: u32,
    smallest_divider: u32,
    largest_divider: u32,
    smallest_prescaler: u32,
    largest_prescaler: u32,
}

impl SwoSpeeds {
    pub fn fastest(&self) -> u32 {
        self.base / self.smallest_divider.max(1)
    }

    /// Whether a divider comes near enough to this speed.
    pub fn can(&self, speed: u32) -> bool {
        let range = self.smallest_divider.max(1)..=self.largest_divider.max(1);
        let divider = (self.base + speed / 2) / speed.max(1);
        range.contains(&divider) && (self.base / divider).abs_diff(speed) <= speed / 50
    }
}

/// Reset type of Cortex-M cores that uses the reset line.
const RESET_LINE: c_int = 2;
/// Breakpoint for Thumb code, in hardware or in flash as the library decides.
const BREAKPOINT_THUMB: u32 = 0xFFFF_FFF2;

const NO_PORT: &str = "the debug port of the chip does not answer";

pub struct Library {
    path: PathBuf,
    get_version: Plain,
    get_firmware: GetText,
    select_by_serial: WithU32,
    open_ex: OpenEx,
    close: PlainVoid,
    exec_command: ExecCommand,
    tif_select: WithInt,
    set_speed: SetU32,
    connect: Plain,
    read_mem: ReadMem,
    read_mem_u32: ReadMemU32,
    write_mem: WriteMem,
    is_halted: PlainChar,
    halt: PlainChar,
    go: PlainVoid,
    step: PlainChar,
    reset: Plain,
    set_reset_type: WithInt,
    read_reg: WithIntToU32,
    write_reg: WriteReg,
    set_breakpoint: SetBreakpoint,
    clear_breakpoint: WithInt,
    download_file: DownloadFile,
    erase_chip: Plain,
    device_info: GetDevice,
    get_hw_status: GetHwStatus,
    set_unlock_dialog: SetDialog,
    configure: Configure,
    read_port: ReadPort,
    write_port: WritePort,
    swo_control: SwoControl,
    swo_read: SwoRead,
    // Declared last: the functions above are valid only while it is loaded.
    handle: libloading::Library,
}

fn find() -> Result<PathBuf> {
    tools::find(Tool::JLink, None).ok_or_else(|| {
        Error::VendorLibrary("the J-Link Software is not installed. J-Link probes need it".into())
    })
}

/// The firmware that another copy of the library has for a probe with `firmware`,
/// if it tells. Needs no probe.
pub fn firmware_for(path: &Path, firmware: &str) -> Result<Option<String>> {
    let failed = |error: libloading::Error| Error::VendorLibrary(with_cause(&error));
    // SAFETY: the path points to SEGGER's library, whose initialisation code has
    // no preconditions.
    let library = unsafe { libloading::Library::new(path) }.map_err(failed)?;
    // SAFETY: the type matches the C signature of this name.
    let get: libloading::Symbol<GetFirmwareFor> =
        unsafe { library.get("JLINKARM_GetEmbeddedFWString") }.map_err(failed)?;
    let name = c_string(firmware)?;
    let mut text = [0u8; 256];
    // SAFETY: `name` is a C string, and the length of the buffer is correct.
    let result = unsafe { get(name.as_ptr(), text.as_mut_ptr().cast(), text.len() as c_int) };
    let text = CStr::from_bytes_until_nul(&text).unwrap_or_default();
    Ok((result >= 0 && !text.is_empty()).then(|| text.to_string_lossy().into_owned()))
}

impl Library {
    pub fn load() -> Result<Self> {
        let path = find()?;
        // SAFETY: the path points to SEGGER's library, whose initialisation
        // code has no preconditions.
        let handle = unsafe { libloading::Library::new(&path) }.map_err(|e| {
            Error::VendorLibrary(format!(
                "cannot load {} in this {} program: {}",
                path.display(),
                env::consts::ARCH,
                with_cause(&e)
            ))
        })?;

        macro_rules! symbol {
            ($name:literal) => {{
                // SAFETY: each field's type matches the library's C signature
                // for this name, and the handle is kept alive in the struct.
                let symbol = unsafe { handle.get($name) };
                *symbol.map_err(|e| Error::VendorLibrary(e.to_string()))?
            }};
        }

        Ok(Self {
            path,
            get_version: symbol!("JLINKARM_GetDLLVersion"),
            get_firmware: symbol!("JLINKARM_GetFirmwareString"),
            select_by_serial: symbol!("JLINKARM_EMU_SelectByUSBSN"),
            open_ex: symbol!("JLINKARM_OpenEx"),
            close: symbol!("JLINKARM_Close"),
            exec_command: symbol!("JLINKARM_ExecCommand"),
            tif_select: symbol!("JLINKARM_TIF_Select"),
            set_speed: symbol!("JLINKARM_SetSpeed"),
            connect: symbol!("JLINKARM_Connect"),
            read_mem: symbol!("JLINKARM_ReadMem"),
            read_mem_u32: symbol!("JLINKARM_ReadMemU32"),
            write_mem: symbol!("JLINKARM_WriteMem"),
            is_halted: symbol!("JLINKARM_IsHalted"),
            halt: symbol!("JLINKARM_Halt"),
            go: symbol!("JLINKARM_Go"),
            step: symbol!("JLINKARM_Step"),
            reset: symbol!("JLINKARM_Reset"),
            set_reset_type: symbol!("JLINKARM_SetResetType"),
            read_reg: symbol!("JLINKARM_ReadReg"),
            write_reg: symbol!("JLINKARM_WriteReg"),
            set_breakpoint: symbol!("JLINKARM_SetBPEx"),
            clear_breakpoint: symbol!("JLINKARM_ClrBPEx"),
            download_file: symbol!("JLINK_DownloadFile"),
            erase_chip: symbol!("JLINK_EraseChip"),
            device_info: symbol!("JLINKARM_DEVICE_GetInfo"),
            get_hw_status: symbol!("JLINKARM_GetHWStatus"),
            set_unlock_dialog: symbol!("JLINK_SetHookUnsecureDialog"),
            configure: symbol!("JLINKARM_CORESIGHT_Configure"),
            read_port: symbol!("JLINKARM_CORESIGHT_ReadAPDPReg"),
            write_port: symbol!("JLINKARM_CORESIGHT_WriteAPDPReg"),
            swo_control: symbol!("JLINKARM_SWO_Control"),
            swo_read: symbol!("JLINKARM_SWO_Read"),
            handle,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn version(&self) -> String {
        // SAFETY: takes no arguments and needs no connection.
        format_version(unsafe { (self.get_version)() })
    }

    pub fn select_usb(&self, serial: u32) -> Result<()> {
        // SAFETY: plain integer argument.
        if unsafe { (self.select_by_serial)(serial) } < 0 {
            return Err(Error::ProbeNotFound(format!("J-Link {serial}")));
        }
        Ok(())
    }

    pub fn open(&self) -> Result<()> {
        // SAFETY: both log callbacks are optional and may be null.
        let message = unsafe { (self.open_ex)(ptr::null(), ptr::null()) };
        if message.is_null() {
            return Ok(());
        }
        // SAFETY: on failure the library returns a static C string.
        let text = unsafe { CStr::from_ptr(message) };
        Err(Error::Usb(text.to_string_lossy().into_owned()))
    }

    /// A locked chip opens only if all of it is erased. Without a window the
    /// library agrees to that by itself, so it is answered here. Only on an open
    /// connection: before, this never returns.
    pub fn answer_unlocking(&self, allowed: bool) {
        let answer = if allowed {
            erase_and_unlock
        } else {
            keep_locked
        };
        // SAFETY: both functions stay valid until the process ends.
        unsafe { (self.set_unlock_dialog)(answer) };
    }

    /// Such as `J-Link OB-SAM3U128-V2-NordicSemi compiled Jul  8 2025`.
    pub fn firmware(&self) -> String {
        let mut text = [0u8; 256];
        // SAFETY: the length of the buffer is correct.
        unsafe { (self.get_firmware)(text.as_mut_ptr().cast(), text.len() as c_int) };
        let text = CStr::from_bytes_until_nul(&text).unwrap_or_default();
        text.to_string_lossy().into_owned()
    }

    pub fn close(&self) {
        // SAFETY: closing is allowed in any state.
        unsafe { (self.close)() }
    }

    pub fn execute(&self, command: &str) -> Result<()> {
        let text = c_string(command)?;
        let mut error = [0u8; 256];
        // SAFETY: `text` is a C string and the buffer length is correct.
        unsafe {
            (self.exec_command)(
                text.as_ptr(),
                error.as_mut_ptr().cast(),
                error.len() as c_int,
            )
        };
        // Errors are reported in the buffer. The return value varies by command.
        match CStr::from_bytes_until_nul(&error) {
            Ok(e) if e.is_empty() => Ok(()),
            Ok(e) => Err(Error::VendorLibrary(format!(
                "`{command}`: {}",
                e.to_string_lossy()
            ))),
            Err(_) => Err(Error::VendorLibrary(format!("`{command}` failed"))),
        }
    }

    pub fn select_wires(&self, interface: c_int, speed_khz: u32) {
        // SAFETY: plain integer arguments, on an open connection.
        unsafe {
            (self.tif_select)(interface);
            (self.set_speed)(speed_khz);
        }
    }

    /// Prepares the wires for [`Self::read_port`], without looking for a core.
    pub fn start_raw(&self) -> Result<()> {
        // SAFETY: an empty C string is right for SWD.
        check(unsafe { (self.configure)(c"".as_ptr()) }, NO_PORT)
    }

    /// Sends bits over the wires as they are, and returns the three bits from
    /// `answer` on, and the 32 behind them. Nothing else here needs these
    /// functions, so an old library without them stays useful.
    pub fn exchange_bits(
        &self,
        driven: &[u8],
        values: &[u8],
        count: usize,
        answer: usize,
    ) -> Result<(u32, u32)> {
        let bytes = count.div_ceil(8);
        assert!(driven.len() >= bytes && values.len() >= bytes && answer + 35 <= count);
        let missing = |error: libloading::Error| Error::VendorLibrary(with_cause(&error));
        // SAFETY: the types match the C signatures of these names, and the
        // library stays loaded as long as `self` lives.
        let (store, sync, get) = unsafe {
            (
                self.handle
                    .get::<StoreBits>("JLINK_SWD_StoreRaw")
                    .map_err(missing)?,
                self.handle
                    .get::<PlainVoid>("JLINK_SWD_SyncBits")
                    .map_err(missing)?,
                self.handle
                    .get::<GetBits>("JLINK_SWD_GetU32")
                    .map_err(missing)?,
            )
        };
        // SAFETY: both buffers hold `count` bits, and the answer lies within them.
        let (okay, number) = unsafe {
            let start = store(driven.as_ptr(), values.as_ptr(), count as u32);
            sync();
            let answer = start + answer as c_int;
            (get(answer), get(answer + 3))
        };
        Ok((okay & 0b111, number))
    }

    pub fn read_port(&self, port: Port, register: u8) -> Result<u32> {
        let mut value = 0;
        // SAFETY: `value` is written only during the call.
        let result = unsafe { (self.read_port)(register, port as u8, &mut value) };
        check(result, NO_PORT).map(|()| value)
    }

    pub fn write_port(&self, port: Port, register: u8, value: u32) -> Result<()> {
        // SAFETY: plain integer arguments, on an open connection.
        check(
            unsafe { (self.write_port)(register, port as u8, value) },
            NO_PORT,
        )
    }

    /// Resets the chip if the core does not answer at once.
    pub fn connect(&self) -> Result<()> {
        // SAFETY: no arguments, on an open connection.
        let result = unsafe { (self.connect)() };
        if result < 0 && WAS_ASKED.load(Ordering::Relaxed) {
            return Err(Error::Locked);
        }
        if result < 0 {
            return Err(Error::Target(format!(
                "J-Link cannot connect (code {result}); check power, wiring and device name"
            )));
        }
        Ok(())
    }

    /// Aligned words are read in one access each, as peripherals need.
    pub fn read_memory(&self, address: u32, data: &mut [u8]) -> Result<()> {
        let ok = if address.is_multiple_of(4) && data.len().is_multiple_of(4) {
            let count = data.len() / 4;
            let mut words = vec![0u32; count];
            let mut status = vec![0u8; count];
            // SAFETY: both buffers hold `count` items.
            let done = unsafe {
                (self.read_mem_u32)(
                    address,
                    count as u32,
                    words.as_mut_ptr(),
                    status.as_mut_ptr(),
                )
            };
            for (bytes, word) in data.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                *bytes = word.to_le_bytes();
            }
            done == count as c_int && status.iter().all(|s| *s == 0)
        } else {
            // SAFETY: the buffer holds as many bytes as requested.
            let result =
                unsafe { (self.read_mem)(address, data.len() as u32, data.as_mut_ptr().cast()) };
            result == 0
        };
        if ok {
            Ok(())
        } else {
            Err(Error::Target(format!("cannot read {address:#010x}")))
        }
    }

    pub fn write_memory(&self, address: u32, data: &[u8]) -> Result<()> {
        // SAFETY: the buffer holds as many bytes as requested.
        let done = unsafe { (self.write_mem)(address, data.len() as u32, data.as_ptr().cast()) };
        if done < 0 || done as usize != data.len() {
            return Err(Error::Target(format!("cannot write {address:#010x}")));
        }
        Ok(())
    }

    pub fn is_halted(&self) -> Result<bool> {
        // SAFETY: no arguments, on an open connection.
        match unsafe { (self.is_halted)() } {
            0 => Ok(false),
            1.. => Ok(true),
            _ => Err(Error::Target("the connection to the chip is lost".into())),
        }
    }

    pub fn halt(&self) -> Result<()> {
        // SAFETY: no arguments, on an open connection.
        check(unsafe { (self.halt)() }.into(), "cannot halt the core")
    }

    pub fn go(&self) {
        // SAFETY: no arguments, on an open connection.
        unsafe { (self.go)() }
    }

    pub fn step(&self) -> Result<()> {
        // SAFETY: no arguments, on an open connection.
        check(unsafe { (self.step)() }.into(), "cannot step")
    }

    /// Resets through the reset line instead of a register.
    pub fn use_reset_line(&self) {
        // SAFETY: plain integer argument. It returns the previous type.
        unsafe { (self.set_reset_type)(RESET_LINE) };
    }

    /// Resets the chip and halts it.
    pub fn reset(&self) -> Result<()> {
        // SAFETY: no arguments, on an open connection.
        check(unsafe { (self.reset)() }, "cannot reset the chip")
    }

    pub fn read_register(&self, register: Register) -> u32 {
        // SAFETY: plain integer argument.
        unsafe { (self.read_reg)(number(register)) }
    }

    pub fn write_register(&self, register: Register, value: u32) -> Result<()> {
        // SAFETY: plain integer arguments.
        match unsafe { (self.write_reg)(number(register), value) } {
            0 => Ok(()),
            _ => Err(Error::Target("cannot write the register".into())),
        }
    }

    /// Returns a handle for [`Self::clear_breakpoint`].
    pub fn set_breakpoint(&self, address: u32) -> Result<c_int> {
        // SAFETY: plain integer arguments.
        match unsafe { (self.set_breakpoint)(address, BREAKPOINT_THUMB) } {
            handle @ 1.. => Ok(handle),
            _ => Err(Error::Target(format!(
                "no free breakpoint for {address:#010x}"
            ))),
        }
    }

    pub fn clear_breakpoint(&self, handle: c_int) -> Result<()> {
        // SAFETY: plain integer argument.
        check(
            unsafe { (self.clear_breakpoint)(handle) },
            "cannot remove the breakpoint",
        )
    }

    /// Writes a file to the chip. ELF files contain their own addresses.
    pub fn download(&self, file: &Path) -> Result<()> {
        let text = c_string(&file.to_string_lossy())?;
        // SAFETY: `text` is a C string that outlives the call.
        match unsafe { (self.download_file)(text.as_ptr(), 0) } {
            0.. => Ok(()),
            code => Err(Error::Target(format!(
                "J-Link cannot program {} (code {code})",
                file.display()
            ))),
        }
    }

    pub fn erase(&self) -> Result<()> {
        // SAFETY: the connection to the chip is open.
        match unsafe { (self.erase_chip)() } {
            0.. => Ok(()),
            code => Err(Error::Target(format!(
                "J-Link cannot erase the chip (code {code}). Parts of the flash can be \
                 write-protected, see the option bytes"
            ))),
        }
    }

    /// All chips that the library knows. Needs no probe.
    pub fn chips(&self) -> Vec<Chip> {
        // SAFETY: an index of -1 asks for the number of chips.
        let count = unsafe { (self.device_info)(-1, ptr::null_mut()) };
        let mut chips = Vec::new();
        for index in 0..count {
            // SAFETY: zeros are valid for all fields, also for the pointers.
            let mut info: DeviceInfo = unsafe { std::mem::zeroed() };
            info.size = size_of::<DeviceInfo>() as u32;
            // SAFETY: the library fills at most `size` bytes. The struct is
            // larger than the one it uses.
            unsafe { (self.device_info)(index, &mut info) };
            let text = |text: *const c_char| {
                if text.is_null() {
                    return String::new();
                }
                // SAFETY: the texts are static C strings of the library.
                let text = unsafe { CStr::from_ptr(text) };
                text.to_string_lossy().into_owned()
            };
            let name = text(info.name);
            if !name.is_empty() {
                chips.push(Chip {
                    name,
                    maker: text(info.maker),
                    is_supported: is_cortex_m(info.core),
                });
            }
        }
        chips
    }

    pub fn swo_speeds(&self) -> Result<SwoSpeeds> {
        let mut speeds = SwoSpeeds {
            size: size_of::<SwoSpeeds>() as u32,
            interface: SWO_UART,
            ..SwoSpeeds::default()
        };
        // SAFETY: the struct has the layout that this command expects.
        let result = unsafe { (self.swo_control)(SWO_SPEEDS, (&raw mut speeds).cast()) };
        check(result, "this J-Link cannot receive the SWO pin")?;
        Ok(speeds)
    }

    pub fn start_swo(&self, speed: u32) -> Result<()> {
        let mut start = SwoStart {
            size: size_of::<SwoStart>() as u32,
            interface: SWO_UART,
            speed,
        };
        // SAFETY: the struct has the layout that this command expects.
        let result = unsafe { (self.swo_control)(SWO_START, (&raw mut start).cast()) };
        check(result, "cannot receive the SWO pin")
    }

    pub fn stop_swo(&self) {
        // SAFETY: this command takes no argument.
        unsafe { (self.swo_control)(SWO_STOP, ptr::null_mut()) };
    }

    /// Takes everything that has arrived.
    pub fn read_swo(&self) -> Vec<u8> {
        let mut data = vec![0; 1 << 16];
        let mut length = data.len() as u32;
        // SAFETY: the buffer holds `length` bytes. The library writes the
        // number that it has copied there.
        unsafe { (self.swo_read)(data.as_mut_ptr(), 0, &mut length) };
        data.truncate(length as usize);
        if length > 0 {
            // Reading alone leaves them in the buffer of the library.
            // SAFETY: the argument is the number of bytes to remove.
            unsafe { (self.swo_control)(SWO_FLUSH, (&raw mut length).cast()) };
        }
        data
    }

    pub fn hardware_status(&self) -> Result<HwStatus> {
        let mut status = HwStatus::default();
        // SAFETY: the struct has the layout the library expects.
        if unsafe { (self.get_hw_status)(&mut status) } != 0 {
            return Err(Error::Usb("cannot read J-Link status".into()));
        }
        Ok(status)
    }
}

fn check(result: c_int, problem: &str) -> Result<()> {
    if result < 0 {
        return Err(Error::Target(format!("{problem} (code {result})")));
    }
    Ok(())
}

/// The system's own explanation, such as a CPU mismatch, is in the source error.
fn with_cause(error: &dyn std::error::Error) -> String {
    match error.source() {
        Some(cause) => format!("{error}: {cause}"),
        None => error.to_string(),
    }
}

/// SEGGER encodes 7.88h as 78808: two decimals and a letter index.
fn format_version(number: c_int) -> String {
    let revision = match number % 100 {
        n @ 1..=26 => char::from(b'a' + n as u8 - 1).to_string(),
        _ => String::new(),
    };
    format!("{}.{:02}{revision}", number / 10_000, (number / 100) % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_versions() {
        assert_eq!(format_version(78_808), "7.88h");
        assert_eq!(format_version(101_400), "10.14");
    }

    #[test]
    fn registers_have_the_numbers_of_segger() {
        assert_eq!(number(Register::PSP), 18);
        let number_of = |name| number(probe::Architecture::Arm.register(name).unwrap());
        assert_eq!(number_of("fpscr"), 32);
        assert_eq!(number_of("s0"), 33);
        assert_eq!(number_of("s31"), 64);
    }

    #[test]
    fn status_layout_matches_the_library() {
        assert_eq!(size_of::<HwStatus>(), 8);
    }
}
