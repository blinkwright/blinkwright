//! Compares with what GCC says about the same functions.

use std::{collections::HashMap, fs, process::Command};

use super::*;

const SOURCE: &str = r#"
typedef unsigned u32;
volatile u32 sink;
extern u32 _estack;
__attribute__((noinline)) void leaf(u32 *p) { sink = p[1]; }
__attribute__((noinline)) void small(u32 a) { u32 b[4]; b[1] = a; leaf(b); sink++; }
__attribute__((noinline)) void large(u32 a) { u32 b[300]; b[1] = a; leaf(b); small(a); sink++; }
__attribute__((noinline)) void early(u32 a) { if (!a) return; u32 b[20]; b[1] = a; leaf(b); sink++; }
__attribute__((noinline)) u32 many(u32 a) {
    u32 b[8];
    switch (a) {
    case 0: small(1); return 3;
    case 1: leaf(b); return 5;
    case 2: early(4); return 9;
    case 3: large(4); return 11;
    case 4: small(7); leaf(b); return 2;
    case 5: early(9); small(3); return 1;
    default: return sink;
    }
}
__attribute__((noinline)) u32 again(u32 a) { u32 b[2]; leaf(b); return a ? again(a - 1) + b[0] : 0; }
__attribute__((noinline)) void sized(u32 a) { u32 b[a]; leaf(b); sink++; }
void (*volatile hook)(void);
__attribute__((noinline)) void pointer(void) { hook(); sink++; }
void task(void) { u32 b[10]; leaf(b); for (;;) small(1); }
void tick(void) { early(sink); }
int main(void) { large(1); many(sink); again(3); sized(sink); pointer(); hook = task; for (;;) ; }
void reset(void) { main(); }
__attribute__((section(".vectors"), used)) void *const table[] = { &_estack, reset, 0, tick, tick };
"#;
const SCRIPT: &str = "_estack = 0x20005000; _Min_Stack_Size = 0x400;
SECTIONS { .vectors 0x08000000 : { KEEP(*(.vectors)) } .text : { *(.text* .rodata*) }
.bss 0x20000000 : { *(.data* .bss* COMMON) } /DISCARD/ : { *(.ARM.exidx*) } }";

/// Own use of each function, as `gcc -fstack-usage` writes it.
fn told_by_gcc(text: &str) -> HashMap<String, u32> {
    let lines = text.lines().filter(|line| line.ends_with("static"));
    let functions = lines.filter_map(|line| {
        let mut fields = line.split('\t');
        let name = fields.next()?.rsplit(':').next()?.to_owned();
        Some((name, fields.next()?.parse().ok()?))
    });
    functions.collect()
}

#[test]
fn agrees_with_gcc_for_each_core_and_optimization() {
    agrees_with(tools::Tool::Compiler, &[]);
}

#[test]
fn agrees_with_clang_for_each_core_and_optimization() {
    // Clang turns more calls into jumps, but not with this.
    let options = ["--target=arm-none-eabi", "-fno-optimize-sibling-calls"];
    agrees_with(tools::Tool::Llvm, &options);
}

fn agrees_with(tool: tools::Tool, options: &[&str]) {
    let Some(compiler) = tools::find(tool, None) else {
        return eprintln!("skipped: the {} is missing", tool.name());
    };
    let folder = std::env::temp_dir();
    let folder = folder.join(format!("blinkwright-stack-{tool:?}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.c"), SOURCE).unwrap();
    fs::write(folder.join("chip.ld"), SCRIPT).unwrap();
    for core in ["cortex-m0", "cortex-m4", "cortex-m33"] {
        for level in ["-O0", "-Os", "-O2"] {
            let what = format!("{core} {level}");
            let output = Command::new(&compiler)
                .current_dir(&folder)
                .args(options)
                .args([&format!("-mcpu={core}"), "-mthumb", level, "-ffreestanding"])
                .args(["-fstack-usage", "-c", "main.c", "-o", "main.o"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{what}: {output:?}");
            let output = Command::new(&compiler)
                .current_dir(&folder)
                .args(options)
                .args([
                    &format!("-mcpu={core}"),
                    "-mthumb",
                    "-nostartfiles",
                    "-Tchip.ld",
                ])
                .args(["main.o", "-o", "main.elf"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{what}: {output:?}");
            let data = fs::read(folder.join("main.elf")).unwrap();
            let gcc = told_by_gcc(&fs::read_to_string(folder.join("main.su")).unwrap());
            assert!(gcc.len() > 8, "{what}");
            check(&data, &gcc, &what);
        }
    }
    fs::remove_dir_all(&folder).ok();
}

fn check(data: &[u8], gcc: &HashMap<String, u32>, what: &str) {
    let file = object::File::parse(data).unwrap();
    let mut memory = Memory(Vec::new());
    for section in file.sections() {
        memory
            .0
            .push((section.address() as u32, section.data().unwrap()));
    }
    let (mut functions, constants) = symbols(&file, true);
    let starts = functions.keys().copied().collect();
    let cases = functions
        .iter()
        .filter(|(_, f)| f.name.starts_with("__gnu_thumb1_case"))
        .map(|(address, _)| *address)
        .collect();
    let walk = Walk {
        memory: &memory,
        constants: &constants,
        starts: &starts,
        cases: &cases,
    };
    for (start, function) in &mut functions {
        walk.follow(*start, function);
        if let Some(bytes) = gcc.get(&function.name) {
            assert_eq!(function.own, *bytes, "{} on {what}", function.name);
        }
    }

    let report = analyze(data).unwrap();
    assert_eq!(report.reserved, Some(0x400));
    let entry = |name: &str| report.entries.iter().find(|e| e.name == name).unwrap();
    let reset = entry("reset");
    assert_eq!(reset.kind, Kind::Start);
    assert_eq!(
        reset.at_least,
        [Limit::Pointer, Limit::Recursion, Limit::Dynamic].into(),
        "{what}"
    );
    assert_eq!(
        reset.path.iter().map(|call| call.bytes).sum::<u64>(),
        reset.bytes
    );
    assert!(reset.bytes > 1200, "{what}: {reset:?}");
    assert!(reset.path.iter().any(|call| call.function == "large"));
    let tick = entry("tick");
    assert_eq!((tick.kind, tick.at_least.len()), (Kind::Interrupt, 0));
    assert_eq!(entry("task").kind, Kind::Pointer, "{what}");
}

/// A trap has its own return, and large frames need more instructions.
fn riscv_source() -> String {
    let source = SOURCE.replace(
        "void tick(void)",
        "__attribute__((interrupt)) void tick(void)",
    );
    // More than one instruction can add, a jump out of a function, and the
    // registers that a deep function saves.
    source.replace(
        "int main(void) {",
        "__attribute__((noinline)) void huge(u32 a) { u32 b[3000]; b[1] = a; leaf(b); sink++; }
        __attribute__((noinline)) u32 busy(u32 a, u32 b, u32 c, u32 d) {
            u32 e = many(a), f = many(b), g = many(c), h = many(d);
            leaf(&e); return e + f * g + h + many(a + b) * c + d;
        }
        __attribute__((noinline)) void hand_over(u32 a) { hook(); huge(a); }
        int main(void) { hand_over(busy(1, 2, 3, 4));",
    )
}

#[test]
fn agrees_with_gcc_for_risc_v() {
    let folders = tools::framework_compilers().into_iter();
    let names = ["riscv32-esp-elf-gcc", "riscv64-zephyr-elf-gcc"];
    let mut programs = folders.flat_map(|folder| {
        names.map(|name| folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
    });
    let Some(compiler) = programs.find(|path| path.is_file()) else {
        return eprintln!("skipped: no compiler for RISC-V");
    };
    let folder = std::env::temp_dir().join(format!("blinkwright-riscv-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.c"), riscv_source()).unwrap();
    let script = "_estack = 0x20005000; _Min_Stack_Size = 0x400; ENTRY(reset)
        SECTIONS { .text 0x08000000 : { *(.text* .rodata* .vectors) }
        .bss 0x20000000 : { __global_pointer$ = . + 0x800; *(.data* .sdata* .bss* .sbss* COMMON) } }";
    fs::write(folder.join("chip.ld"), script).unwrap();
    let chips = [
        &["-march=rv32imc_zicsr_zifencei"][..],
        &["-march=rv32imac_zicsr_zifencei", "-mcmodel=medany"],
        &["-march=rv32imac_zicsr_zifencei", "-msave-restore"],
        &["-march=rv32imac_zicsr_zifencei", "-mno-relax"],
        &["-march=rv32ima_zicsr_zifencei"],
        &["-march=rv32imac_zicsr_zifencei_zba_zbb_zcmp"],
    ];
    for chip in chips {
        for level in ["-O0", "-Os", "-O2"] {
            let what = format!("{chip:?} {level}");
            let run = |arguments: &[&str]| {
                let output = Command::new(&compiler)
                    .current_dir(&folder)
                    .args(chip)
                    .args(["-mabi=ilp32", level, "-ffreestanding"])
                    .args(arguments)
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{what}: {output:?}");
            };
            run(&["-fstack-usage", "-c", "main.c", "-o", "main.o"]);
            run(&[
                "-nostdlib",
                "-Tchip.ld",
                "main.o",
                "-lgcc",
                "-o",
                "main.elf",
            ]);
            let data = fs::read(folder.join("main.elf")).unwrap();
            let gcc = told_by_gcc(&fs::read_to_string(folder.join("main.su")).unwrap());
            assert!(gcc.len() > 10, "{what}");
            check_riscv(&data, &gcc, &what);
        }
    }
    fs::remove_dir_all(&folder).ok();
}

fn check_riscv(data: &[u8], gcc: &HashMap<String, u32>, what: &str) {
    let file = object::File::parse(data).unwrap();
    let mut memory = Memory(Vec::new());
    for name in [".text", ".vectors"] {
        if let Some(section) = file.section_by_name(name) {
            memory
                .0
                .push((section.address() as u32, section.data().unwrap()));
        }
    }
    let (mut functions, constants) = symbols(&file, false);
    let starts = functions.keys().copied().collect();
    let walk = riscv_walk(&file, &memory, &constants, &starts).unwrap();
    for (start, function) in &mut functions {
        walk.follow(*start, function);
        // It never returns, so with `-msave-restore` GCC leaves out the call that
        // saves its registers, but still counts it.
        let is_wrong = function.name == "reset" && what.contains("-msave-restore");
        if let Some(bytes) = gcc.get(&function.name).filter(|_| !is_wrong) {
            assert_eq!(function.own, *bytes, "{} on {what}", function.name);
        }
    }
    let many = functions.values().find(|function| function.name == "many");
    let many = many.unwrap();
    // All cases of the table were followed.
    assert!(!many.limits.contains(&Limit::Pointer), "{what}");
    assert!(many.calls.len() >= 8, "{what}: {:?}", many.calls);

    let report = analyze(data).unwrap();
    assert_eq!((report.interrupt_frame, report.reserved), (0, Some(0x400)));
    let entry = |name: &str| report.entries.iter().find(|e| e.name == name).unwrap();
    let reset = entry("reset");
    assert_eq!(reset.kind, Kind::Start);
    assert_eq!(
        reset.at_least,
        [Limit::Pointer, Limit::Recursion, Limit::Dynamic].into(),
        "{what}"
    );
    assert!(reset.bytes > 12_000, "{what}: {reset:?}");
    assert!(reset.path.iter().any(|call| call.function == "huge"));
    let tick = entry("tick");
    assert_eq!((tick.kind, tick.at_least.len()), (Kind::Interrupt, 0));
    assert_eq!(entry("task").kind, Kind::Pointer, "{what}");
    // `main` calls this one, though not as other functions.
    let needs = Needs::read(data).unwrap();
    let start = functions.iter().find(|(_, f)| f.name == "reset");
    let start = *start.unwrap().0;
    assert_eq!(needs.at(start), Some((reset.bytes, true)));
    assert_eq!(needs.at(0x2000_0000), None);
    let is_helper = |entry: &&Entry| entry.name == "__riscv_save_0";
    assert_eq!(report.entries.iter().find(is_helper), None, "{what}");
}

#[test]
fn explains_what_it_cannot_read() {
    assert!(analyze(b"text").unwrap_err().contains("ELF"));
}
