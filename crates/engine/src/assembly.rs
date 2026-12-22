//! The instructions of the program, as the disassembler of the Arm compiler
//! shows them, together with the source lines that they come from.

use std::{
    collections::HashMap,
    env, fs,
    ops::Range,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

use api::{Assembly, Instruction, Location};
use probe::Architecture;
use symbols::Program;

use crate::{Error, Result, error};

/// Shown at once, when a function is longer or nobody knows its end.
const MOST: u32 = 16 * 1024;
/// Shown of code that belongs to no known function.
pub(crate) const UNKNOWN: u32 = 256;

/// What the disassembler reads.
pub(crate) enum Code<'a> {
    Program(&'a Path),
    /// The content of such a file, from a saved state.
    Image(&'a [u8]),
    /// Bytes from the chip, for code that is not in the program.
    Bytes(&'a [u8], Architecture),
}

/// The program of the compiler that shows instructions.
pub(crate) fn disassembler(core: Architecture, chip: &str) -> String {
    match core {
        Architecture::Arm => "arm-none-eabi-objdump".into(),
        Architecture::RiscV => "riscv32-esp-elf-objdump".into(),
        Architecture::Xtensa => {
            let family = project::esp_target(chip).unwrap_or_else(|| "esp32".into());
            format!("xtensa-{family}-elf-objdump")
        }
    }
}

/// The function around an address, or the code from there on.
pub(crate) fn place(program: &Program, address: u32) -> (Option<String>, Range<u32>) {
    match program.code_around(address) {
        Some((name, range)) => {
            // Keeps the address inside.
            let start = range.start.max(address.saturating_sub(MOST / 2) & !1);
            let end = range.end.min(start.saturating_add(MOST));
            (Some(name.to_owned()), start..end)
        }
        None => (None, address..address.saturating_add(UNKNOWN)),
    }
}

pub(crate) fn read(
    disassembler: &Path,
    code: Code<'_>,
    range: &Range<u32>,
) -> Result<Vec<Instruction>> {
    let mut command = Command::new(disassembler);
    let mut temporary = None;
    let mut program = |elf: &Path| {
        command
            .args(["-d", "-z", "-C"])
            .arg(format!("--start-address={:#x}", range.start))
            .arg(format!("--stop-address={:#x}", range.end))
            .arg(elf);
    };
    match code {
        Code::Program(elf) => program(elf),
        Code::Image(content) => {
            let path = temporary_file(content)?;
            program(&path);
            temporary = Some(path);
        }
        Code::Bytes(bytes, core) => {
            let path = temporary_file(bytes)?;
            command
                .args(["-D", "-z", "-b", "binary"])
                .args(match core {
                    Architecture::Arm => &["-marm", "-Mforce-thumb"][..],
                    Architecture::RiscV => &["-mriscv:rv32"],
                    Architecture::Xtensa => &["-mxtensa"],
                })
                .arg(format!("--adjust-vma={:#x}", range.start))
                .arg(&path);
            temporary = Some(path);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.stdin(Stdio::null()).output();
    if let Some(path) = temporary {
        fs::remove_file(path).ok();
    }
    let output = output.map_err(|error| Error(format!("{}: {error}", disassembler.display())))?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return error(format!("the disassembler failed: {}", why.trim()));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.lines().filter_map(parse).collect())
}

/// Every call has its own file, because two projects can ask at once.
fn temporary_file(content: &[u8]) -> Result<PathBuf> {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("blinkwright-code-{}-{number}.bin", std::process::id());
    let path = env::temp_dir().join(name);
    fs::write(&path, content).map_err(|error| Error(error.to_string()))?;
    Ok(path)
}

/// A line such as ` 8000046:\t4b11      \tldr\tr3, [pc, #68]\t@ (800008c <x>)`.
fn parse(line: &str) -> Option<Instruction> {
    let mut parts = line.split('\t');
    let address = parts.next()?.trim().strip_suffix(':')?;
    let address = u32::from_str_radix(address, 16).ok()?;
    let code = parts.next()?.trim().to_owned();
    let name = parts.next()?.trim().to_owned();
    let rest: Vec<&str> = parts
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let arguments = rest.join("  ");
    let target = name
        .starts_with(['b', 'c', 'j'])
        .then(|| target(&arguments))
        .flatten();
    Some(Instruction {
        address,
        code,
        name,
        arguments,
        target,
        location: None,
        source: None,
    })
}

/// Where a jump goes: the number before the name of the place.
fn target(arguments: &str) -> Option<u32> {
    let (before, _) = arguments.split_once(" <")?;
    let number = before.rsplit([' ', ',', '(']).next()?;
    u32::from_str_radix(number, 16).ok()
}

/// Puts the source line at the first instruction of each group.
pub(crate) fn add_source(
    program: &Program,
    folder: &Path,
    function: Option<String>,
    mut instructions: Vec<Instruction>,
) -> Assembly {
    let mut files: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut last: Option<Location> = None;
    for instruction in &mut instructions {
        let location = program.location(instruction.address);
        if let Some(location) = &location
            && Some(location) != last.as_ref()
        {
            let lines = files.entry(location.file.clone()).or_insert_with(|| {
                let text = fs::read(folder.join(&location.file)).unwrap_or_default();
                let text = String::from_utf8_lossy(&text);
                text.lines().map(|line| line.trim().to_owned()).collect()
            });
            let line = location.line.saturating_sub(1) as usize;
            instruction.source = Some(lines.get(line).cloned().unwrap_or_default());
        }
        instruction.location.clone_from(&location);
        last = location;
    }
    Assembly {
        function,
        instructions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines_of_the_disassembler() {
        let load =
            parse(" 8000046:\t4b11      \tldr\tr3, [pc, #68]\t@ (800008c <x+0x48>)").unwrap();
        assert_eq!((load.address, load.code.as_str()), (0x0800_0046, "4b11"));
        assert_eq!(load.name, "ldr");
        assert_eq!(load.arguments, "r3, [pc, #68]  @ (800008c <x+0x48>)");
        assert_eq!(load.target, None);
        let call = parse(" 8000082:\tf000 f99b \tbl\t80003bc <main>").unwrap();
        assert_eq!(call.target, Some(0x0800_03BC));
        let jump = parse(" 80000b6:\tb123      \tcbz\tr3, 80000c2 <f+0x6>").unwrap();
        assert_eq!(jump.target, Some(0x0800_00C2));
        assert_eq!(parse(" 80000ba:\tbf00      \tnop").unwrap().arguments, "");
        assert!(parse("08000044 <Reset_Handler>:").is_none());
        assert!(parse("Disassembly of section .text:").is_none());
    }
}
