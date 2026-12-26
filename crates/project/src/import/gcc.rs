//! Lets the free Arm GNU compiler build a project of Keil or IAR. The table of
//! interrupts comes from the startup file of the project and the memory from its
//! settings, so no package of the manufacturer is needed.

use std::{fs, path::Path, sync::LazyLock};

use regex::Regex;

use super::{Candidate, cmake::Flags};

pub const STARTUP: &str = "gcc/startup.c";
pub const SCRIPT: &str = "gcc/firmware.ld";
/// Keil's own header, which only switches its library to other functions.
const LIBRARY_HEADER: Header = (
    "gcc/rt_misc.h",
    "/* Made by Blinkwright. GCC needs nothing of what Keil's rt_misc.h has. */\n",
);
/// Words of the other compilers that have the same meaning for GCC.
const WORDS_HEADER: Header = (
    "gcc/blinkwright_words.h",
    "/* Made by Blinkwright. Words of the compilers of Keil and IAR, for GCC. */\n\n\
     #ifndef __irq\n#define __irq\n#endif\n\
     #ifndef __align\n#define __align(size) __attribute__((aligned(size)))\n#endif\n\
     #ifndef __root\n#define __root __attribute__((used))\n#endif\n\
     #ifndef __weak\n#define __weak __attribute__((weak))\n#endif\n\
     #ifndef __forceinline\n#define __forceinline inline __attribute__((always_inline))\n#endif\n",
);
const LARGEST_SOURCE: u64 = 2_000_000;

/// Name and text.
pub type Header = (&'static str, &'static str);

/// Start and size.
pub type Region = (u32, u32);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub flash: Region,
    pub ram: Region,
    /// Beside the first one, such as the RAM at 0x10000000 of an STM32F4.
    pub ram2: Option<Region>,
    pub stack: Option<u32>,
    pub heap: Option<u32>,
}

/// What Keil or IAR tells about the machine.
pub struct Machine {
    /// Such as `cortex-m4`.
    pub core: Option<String>,
    pub fpu: Option<&'static str>,
}

/// New files for a project that GCC can build.
#[derive(Clone, Debug, PartialEq)]
pub struct Files {
    pub startup: String,
    pub script: String,
    pub headers: Vec<Header>,
}

/// Changes the candidate so that GCC builds it. If that is not possible, it
/// stays as it is and the reason comes back.
pub fn convert(
    folder: &Path,
    candidate: &mut Candidate,
    memory: Result<Memory, String>,
    machine: Machine,
) -> Result<(), String> {
    let mut memory = memory?;
    if machine.core.is_none() {
        return Err(format!(
            "The core of {} is not known here.",
            candidate.device
        ));
    }
    let mut sources = Vec::new();
    let mut notes = Vec::new();
    let mut startup = None;
    let mut output = None;
    let mut headers = Vec::new();
    for path in &candidate.sources {
        if let Some(port) = port(folder, path)? {
            // GCC has the whole port in one file.
            if !is_assembly(path) {
                sources.push(port);
            }
            continue;
        }
        let text = read(&folder.join(path));
        if !is_assembly(path) {
            output = output.max(Output::of(&text));
            if text.contains("rt_misc.h") && !headers.contains(&LIBRARY_HEADER) {
                headers.push(LIBRARY_HEADER);
            }
            // The drivers of ST define `__weak` themselves.
            let is_weak = !path.contains("_hal") && WEAK.is_match(&text);
            if (is_weak || WORDS.is_match(&text)) && !headers.contains(&WORDS_HEADER) {
                headers.push(WORDS_HEADER);
            }
            notes.extend(foreign(path, &text));
            sources.push(path.clone());
        } else if startup.is_none() && TABLE.is_match(&text) {
            memory.stack = memory.stack.or_else(|| size(&text, "Stack_Size"));
            memory.heap = memory.heap.or_else(|| size(&text, "Heap_Size"));
            startup = Some((path.clone(), text));
        } else {
            notes.push(format!(
                "{path} is written for another assembler and is left out. Write it again for GCC \
                 if the program needs it."
            ));
        }
    }
    let (origin, text) = startup.ok_or(
        "The project names no startup file with a table of interrupts, which is needed to make \
         one for GCC.",
    )?;
    let vectors = vectors(&text).map_err(|why| format!("{origin}: {why}"))?;
    let includes = candidate.includes.iter();
    let includes = includes.map(|path| Ok(port(folder, path)?.unwrap_or_else(|| path.clone())));
    let mut includes = includes.collect::<Result<Vec<_>, String>>()?;
    if !headers.is_empty() {
        includes.push("gcc".into());
    }
    let core = machine.core.as_deref().unwrap_or_default();
    match missing_cmsis(folder, &includes, core) {
        Some((_, Some(place))) => includes.push(place),
        Some((header, None)) => notes.push(format!(
            "{header} is not in the project, because it came with {}. If the program needs it, \
             copy the folder CMSIS/Include of the chip's drivers here, and add it to the include \
             folders in Build options.",
            candidate.tool.name()
        )),
        None => {}
    }
    candidate.includes = includes;
    sources.insert(0, STARTUP.into());
    candidate.sources = sources;
    candidate.linker_script = Some(SCRIPT.into());
    let has_words = headers.contains(&WORDS_HEADER);
    candidate.files = Some(Files {
        startup: startup_file(&origin, &vectors, text.contains("SystemInit"), output),
        script: script(&candidate.file, &memory),
        headers,
    });
    candidate.flags = Some(flags(machine, has_words));
    notes.push(
        "It is another compiler, so the program is not the same byte for byte. Test it again on \
         the board. It is optimized with -Og, which Build Options can change."
            .into(),
    );
    candidate.notes.append(&mut notes);
    Ok(())
}

/// The header of Arm for this core, if no folder has it, and the folder beside
/// the headers of the chip where it usually is. Keil and IAR bring their own.
fn missing_cmsis(
    folder: &Path,
    includes: &[String],
    core: &str,
) -> Option<(String, Option<String>)> {
    let short = core.replace("cortex-m", "cm");
    let header = format!("core_{short}.h");
    let has = |place: &str| folder.join(place).join(&header).is_file();
    if includes.iter().any(|place| has(place)) {
        return None;
    }
    let near = includes.iter().find_map(|place| {
        let (before, _) = place.split_once("CMSIS/")?;
        let places = ["Include", "Core/Include", "CM3/CoreSupport"];
        let mut places = places.map(|end| format!("{before}CMSIS/{end}")).into_iter();
        places.find(|place| has(place))
    });
    Some((header, near))
}

fn flags(machine: Machine, has_words: bool) -> Flags {
    let common = ["-fno-strict-aliasing", "SHELL:-include blinkwright_words.h"];
    let common = common[..if has_words { 2 } else { 1 }].iter();
    let common: Vec<_> = common.map(|flag| (*flag).to_owned()).collect();
    Flags {
        core: machine.core,
        fpu: machine.fpu.map(str::to_owned),
        float_abi: if machine.fpu.is_some() {
            "hard"
        } else {
            "soft"
        }
        .into(),
        optimization: "Og".into(),
        debug: "g3".into(),
        c_standard: "gnu11".into(),
        cpp_standard: "gnu++14".into(),
        // Keil and IAR accept more of old C than newer versions of GCC.
        c_flags: [&["-fpermissive".to_owned()], &common[..]].concat(),
        cpp_flags: common,
        linker_flags: Vec::new(),
        libraries: Vec::new(),
        library_folders: Vec::new(),
        print_floats: true,
        scan_floats: false,
        nano: true,
    }
}

/// The unit for floating-point numbers of a core, or none.
pub fn fpu(core: &str, is_double: bool) -> Option<&'static str> {
    match (core, is_double) {
        ("cortex-m4", _) => Some("fpv4-sp-d16"),
        ("cortex-m7", true) => Some("fpv5-d16"),
        ("cortex-m7" | "cortex-m33", _) => Some("fpv5-sp-d16"),
        _ => None,
    }
}

pub fn read(path: &Path) -> String {
    let is_small = fs::metadata(path).is_ok_and(|data| data.len() <= LARGEST_SOURCE);
    let bytes = is_small.then(|| fs::read(path).ok()).flatten();
    String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
}

fn is_assembly(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default();
    end.eq_ignore_ascii_case("s") || end.eq_ignore_ascii_case("asm")
}

/// FreeRTOS has another folder for each compiler.
fn port(folder: &Path, path: &str) -> Result<Option<String>, String> {
    let Some(found) = PORT.captures(path) else {
        return Ok(None);
    };
    let place = format!("{}/portable/GCC/{}", &found[1], &found[2]);
    if !folder.join(&place).is_dir() {
        return Err(format!(
            "FreeRTOS needs its part for GCC. Copy the folder portable/GCC/{} of the same version \
             of FreeRTOS to {place}, and import again.",
            &found[2]
        ));
    }
    Ok(Some(format!("{place}{}", &found[3])))
}

static PORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*)/portable/(?:RVDS|IAR|Keil)/([^/]+)(.*)$").unwrap());
static FPUTC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*int[ \t]+fputc[ \t]*\([^;]*$").unwrap());
static PUT_CHAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[^\n;]*(?-u:\b)int[ \t]+__io_putchar[ \t]*\([^;\n]*$").unwrap()
});
static WRITES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*size_t[ \t]+__write[ \t]*\([^;]*$").unwrap());
static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u)\b(?:__irq|__align|__root|__forceinline)\b").unwrap());
static WEAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m-u)^\s*__weak\b").unwrap());
static TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m-u)^(?:__Vectors|__vector_table)\b").unwrap());
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:0[xX][0-9A-Fa-f]+|[0-9]+)$").unwrap());
static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap());

/// What only the other compiler understands. A file that also asks for GCC
/// already takes care of it.
fn foreign(path: &str, text: &str) -> Option<String> {
    if text.contains("__GNUC__") {
        return None;
    }
    let found = [
        (
            "((at(",
            "puts variables at fixed addresses, which GCC ignores. Give them a section in \
             gcc/firmware.ld",
        ),
        (
            "__asm void",
            "has functions in the assembler of Keil. Write them again for GCC",
        ),
        (
            "__packed struct",
            "has structures without gaps, which GCC writes in another way and would lay out \
             differently. Put __attribute__((packed)) behind their closing brace",
        ),
        (
            "#pragma location",
            "puts variables at places that only IAR understands. Give them a section in \
             gcc/firmware.ld",
        ),
    ];
    let (_, about) = found.iter().find(|(mark, _)| text.contains(mark))?;
    Some(format!("{path} {about}."))
}

pub fn number(text: &str) -> Option<u32> {
    let text = text.trim();
    match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

/// `Stack_Size  EQU  0x400;`
fn size(text: &str, name: &str) -> Option<u32> {
    text.lines().find_map(|line| {
        let mut words = line.split([' ', '\t', ';']).filter(|word| !word.is_empty());
        let fits = words.next() == Some(name) && words.next() == Some("EQU");
        fits.then(|| number(words.next()?)).flatten()
    })
}

#[derive(Debug, PartialEq)]
enum Vector {
    Handler(String),
    Number(u32),
}

/// The table of interrupts, without the stack and the reset at its start.
fn vectors(text: &str) -> Result<Vec<Vector>, String> {
    let begin = TABLE.find(text).ok_or("It has no table of interrupts.")?;
    let mut found = Vec::new();
    for (index, line) in text[begin.start()..].lines().enumerate() {
        let line = line.split(';').next().unwrap_or_default();
        let words: Vec<_> = line.split_whitespace().collect();
        let at = words
            .iter()
            .position(|word| word.eq_ignore_ascii_case("DCD"));
        let Some(at) = at else {
            match words.first() {
                None => continue,
                Some(_) if index == 0 => continue,
                // Labels of IAR lie between the entries.
                Some(word) if words.len() == 1 && is_label(word) => continue,
                Some(word) if ["IF", "ELSE", "#if", "#ifdef"].contains(word) => {
                    return Err("The table of interrupts depends on a condition.".into());
                }
                Some(_) => break,
            }
        };
        for entry in words[at + 1..].concat().split(',') {
            found.push(match entry {
                entry if NUMBER.is_match(entry) => {
                    Vector::Number(number(entry).ok_or("A number in the table is too large.")?)
                }
                entry if NAME.is_match(entry) => Vector::Handler(entry.to_owned()),
                // The stack, or a checksum that a tool fills in.
                _ => Vector::Number(0),
            });
        }
    }
    if found.len() < 16 {
        return Err("The table of interrupts is not complete.".into());
    }
    Ok(found.split_off(2))
}

fn is_label(word: &str) -> bool {
    let keywords = ["AREA", "THUMB", "SECTION", "ALIGN", "END", "DATA", "CODE"];
    !keywords.contains(&word) && NAME.is_match(word.trim_end_matches(':'))
}

fn startup_file(
    origin: &str,
    vectors: &[Vector],
    has_init: bool,
    output: Option<Output>,
) -> String {
    let mut names: Vec<&str> = Vec::new();
    for vector in vectors {
        if let Vector::Handler(name) = vector
            && !["Reset_Handler", "Default_Handler"].contains(&name.as_str())
            && !names.contains(&name.as_str())
        {
            names.push(name);
        }
    }
    let weak = names
        .iter()
        .map(|name| format!("WEAK void {name}(void);\n"));
    let entries = vectors.iter().map(|vector| match vector {
        Vector::Handler(name) => format!("    {name},\n"),
        Vector::Number(0) => "    0,\n".into(),
        Vector::Number(value) => format!("    (Handler){value:#010X},\n"),
    });
    let mut text = include_str!("startup.c.txt")
        .replace("\r\n", "\n")
        .replace("@ORIGIN@", origin)
        .replace("@WEAK@\n", &weak.collect::<String>())
        .replace("@ENTRIES@\n", &entries.collect::<String>());
    let (declare, call) = match has_init {
        true => ("void SystemInit(void);\n", "    SystemInit();\n"),
        false => ("", ""),
    };
    text = text
        .replace("@DECLARE@\n", declare)
        .replace("@INIT@\n", call);
    if let Some(output) = output {
        text.push_str(&WRITE.replace("@SEND@", output.code()));
    }
    text
}

/// The function of the program that sends what `printf` writes. If there are
/// several, the last one of these is meant for GCC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Output {
    /// Of IAR, for many letters at once.
    Write,
    /// Of Keil, for each letter.
    Fputc,
    /// ST's examples use it for GCC, in the same files.
    PutChar,
}

impl Output {
    fn of(text: &str) -> Option<Self> {
        if PUT_CHAR.is_match(text) {
            Some(Self::PutChar)
        } else if FPUTC.is_match(text) {
            Some(Self::Fputc)
        } else {
            WRITES.is_match(text).then_some(Self::Write)
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::Write => {
                "size_t __write(int file, const unsigned char *text, size_t size);\n\n\
                 __attribute__((weak)) int _write(int file, const char *text, int size) {\n    \
                 return (int)__write(file, (const unsigned char *)text, (size_t)size);\n}\n"
            }
            Self::Fputc => {
                "int fputc(int letter, FILE *file);\n\n\
                 __attribute__((weak)) int _write(int file, const char *text, int size) {\n    \
                 (void)file;\n    for (int i = 0; i < size; i++) {\n        \
                 fputc(text[i], stdout);\n    }\n    return size;\n}\n"
            }
            Self::PutChar => {
                "int __io_putchar(int letter);\n\n\
                 __attribute__((weak)) int _write(int file, const char *text, int size) {\n    \
                 (void)file;\n    for (int i = 0; i < size; i++) {\n        \
                 __io_putchar(text[i]);\n    }\n    return size;\n}\n"
            }
        }
    }
}

/// Without the second function, the library of GCC keeps short texts until it
/// has a kilobyte of them.
const WRITE: &str = r"
/* `printf` comes here, and the program sends it. */
@SEND@
/* As with Keil and IAR, a text is sent at once. */
__attribute__((constructor)) static void send_at_once(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
}
";

fn script(origin: &str, memory: &Memory) -> String {
    let region = |name: &str, access: &str, (start, size): Region| {
        format!("{name} ({access}) : ORIGIN = {start:#010X}, LENGTH = {size:#X}\n")
    };
    let mut regions = region("FLASH", "rx", memory.flash) + &region("RAM", "xrw", memory.ram);
    if let Some(more) = memory.ram2 {
        regions += &region("RAM2", "xrw", more);
    }
    include_str!("firmware.ld.txt")
        .replace("\r\n", "\n")
        .replace("@ORIGIN@", origin)
        .replace("@REGIONS@\n", &regions)
        .replace("@HEAP@", &format!("{:#X}", memory.heap.unwrap_or(0x200)))
        .replace("@STACK@", &format!("{:#X}", memory.stack.unwrap_or(0x400)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_sends_the_text_of_printf() {
        let of_st = "#ifdef __GNUC__\n  #define PUTCHAR_PROTOTYPE int __io_putchar(int ch)\n#else\n  \
                     #define PUTCHAR_PROTOTYPE int fputc(int ch, FILE *f)\n#endif\n";
        assert_eq!(Output::of(of_st), Some(Output::PutChar));
        assert_eq!(
            Output::of("int fputc(int c, FILE *f) {\n}"),
            Some(Output::Fputc)
        );
        let iar = "size_t __write(int handle, const unsigned char *text, size_t size)\n{\n}";
        assert_eq!(Output::of(iar), Some(Output::Write));
        for other in [
            "int main(void) {}",
            "extern int __io_putchar(int ch);",
            "x = fputc(1, f);",
        ] {
            assert_eq!(Output::of(other), None, "{other}");
        }
        let made = startup_file("startup.s", &[], false, Some(Output::PutChar));
        assert!(made.contains("__io_putchar(text[i])") && made.contains("_IONBF"));
        assert!(!startup_file("startup.s", &[], false, None).contains("setvbuf"));
    }

    #[test]
    fn reads_the_tables_of_both_assemblers() {
        let body =
            "NMI_Handler ; NMI\n DCD HardFault_Handler\n DCD 0\n DCD 0xF108F85F ; boot\n DCD A,B\n"
                .to_owned()
                + &"                DCD 0 ; Reserved\n".repeat(12);
        let keil = format!(
            "Stack_Size EQU 0x00000800;\n        EXPORT __Vectors\n__Vectors DCD __initial_sp ; Top\n \
             DCD Reset_Handler\n DCD {body}__Vectors_End\n AREA |.text|, CODE\n DCD Wrong\n"
        );
        let iar = format!(
            "        PUBLIC __vector_table\n        DATA\n__vector_table\n DCD sfe(CSTACK)\n \
             DCD __iar_program_start\n DCD {body}\n        THUMB\n DCD Wrong\n"
        );
        for text in [&keil, &iar] {
            let found = vectors(text).unwrap();
            assert_eq!(found.len(), 18, "{found:?}");
            assert_eq!(found[0], Vector::Handler("NMI_Handler".into()));
            assert_eq!(found[3], Vector::Number(0xF108_F85F));
            assert_eq!(found[5], Vector::Handler("B".into()));
        }
        assert_eq!(size(&keil, "Stack_Size"), Some(0x800));
        assert!(vectors("__Vectors DCD a\n IF X\n DCD b\n").is_err());
        assert!(vectors("__Vectors DCD a\n DCD b\n").is_err());
    }

    #[test]
    fn warns_about_words_that_only_the_other_compiler_knows() {
        assert!(foreign("a.c", "u8 x __attribute__((at(0x1000)));").is_some());
        assert!(foreign("a.c", "__asm void wait(void) {}").is_some());
        assert!(foreign("a.c", "#ifdef __GNUC__\n#else\n__asm void w(void)").is_none());
        assert!(FPUTC.is_match("int fputc(int ch, FILE *f)\n{"));
        assert!(!FPUTC.is_match("int fputc(int ch, FILE *f);\n"));
    }
}
