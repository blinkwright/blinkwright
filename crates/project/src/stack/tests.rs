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
    let Some(compiler) = tools::find(tools::Tool::Compiler, None) else {
        return eprintln!("skipped: the Arm compiler is missing");
    };
    let folder = std::env::temp_dir().join(format!("blinkwright-stack-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.c"), SOURCE).unwrap();
    fs::write(folder.join("chip.ld"), SCRIPT).unwrap();
    for core in ["cortex-m0", "cortex-m4", "cortex-m33"] {
        for level in ["-O0", "-Os", "-O2"] {
            let what = format!("{core} {level}");
            let output = Command::new(&compiler)
                .current_dir(&folder)
                .args([&format!("-mcpu={core}"), "-mthumb", level, "-ffreestanding"])
                .args(["-fstack-usage", "-c", "main.c", "-o", "main.o"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{what}: {output:?}");
            let output = Command::new(&compiler)
                .current_dir(&folder)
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
    let (mut functions, constants) = symbols(&file);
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

#[test]
fn explains_what_it_cannot_read() {
    assert!(analyze(b"text").unwrap_err().contains("ELF"));
}
