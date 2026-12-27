//! Exercise the standalone firmware and load the same ELF that the engine uses.
use std::{fs, path::Path, process::Command};

use symbols::Program;
use tools::Tool;

#[test]
fn nucleo_vectors_and_sdk_versions() {
    let Some(cmake) = tools::find(Tool::Cmake, None) else {
        return eprintln!("skipped: CMake is missing");
    };
    if [Tool::Ninja, Tool::Compiler]
        .into_iter()
        .any(|tool| tools::find(tool, None).is_none())
    {
        return eprintln!("skipped: Ninja or the Arm compiler is missing");
    }
    let root = std::env::temp_dir().join(format!("blinkwright Arm {}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = tools::search_path_for_builds(None);
    let wanted = [
        "stm32f031k6",
        "stm32f401cc",
        "stm32f401ce",
        "stm32f401re",
        "stm32f407vg",
        "stm32f446re",
        "nucleo-f031k6-hal",
        "nucleo-f401re-hal",
        "nucleo-f446re-hal",
    ];
    for starter in wanted.map(|id| project::starter(id).unwrap()) {
        let folder = project::create_project(&root, starter.id, starter.id).unwrap();
        fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
        let command = || {
            let mut command = Command::new(&cmake);
            command.current_dir(&folder).env("PATH", &path);
            command
        };
        if let Some(cube) = starter.cube {
            let local = folder.join("Drivers");
            let saved = folder.join("saved");
            let installed = tools::cube_available(cube.family, cube.version, cube.device);
            if installed {
                assert!(local.join("package.xml").is_file());
                fs::rename(&local, &saved).unwrap();
            }
            let wrong = folder.join("wrong");
            fs::create_dir(&wrong).unwrap();
            fs::write(
                wrong.join("package.xml"),
                format!(r#"<PackDescription Release="FW.{}.0.0.0"/>"#, cube.family),
            )
            .unwrap();
            let rejected = command()
                .env(format!("STM32CUBE_{}_ROOT", cube.family), wrong)
                .args(["--preset", "debug"])
                .output()
                .unwrap();
            assert!(!rejected.status.success());
            let error = String::from_utf8_lossy(&rejected.stderr);
            assert!(error.contains("found 0.0.0"), "{error}");
            if !installed {
                eprintln!(
                    "skipped: {} requires STM32Cube{} {}",
                    starter.id, cube.family, cube.version
                );
                continue;
            }
            // As in a build by Blinkwright, which finds its own download.
            let own = tools::tools_folder().unwrap();
            let bootstrap = command()
                .env(tools::TOOLS_VARIABLE, own)
                .args(["--preset", "debug"])
                .output()
                .unwrap();
            assert!(bootstrap.status.success(), "{bootstrap:?}");
            assert_eq!(
                fs::read(local.join("package.xml")).unwrap(),
                fs::read(saved.join("package.xml")).unwrap()
            );
            fs::remove_dir_all(&local).unwrap();
            fs::rename(saved, local).unwrap();
        }
        for args in [
            vec!["--preset", "debug"],
            vec!["--build", "--preset", "debug"],
        ] {
            let build = args[0] == "--build";
            let output = command()
                .env("STM32CUBE_F4_ROOT", folder.join("wrong"))
                .env("STM32CUBE_F0_ROOT", folder.join("wrong"))
                .args(args)
                .output()
                .unwrap();
            if build && output.status.success() {
                let log = String::from_utf8_lossy(&output.stdout);
                assert!(log.contains("FLASH:") && log.contains("RAM:"), "{log}");
            }
            assert!(
                output.status.success(),
                "{}: {}{}",
                starter.id,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        check_vectors(&folder, starter);
        for ext in ["elf", "bin", "hex", "map"] {
            assert!(
                folder
                    .join(format!("build/firmware.{ext}"))
                    .metadata()
                    .unwrap()
                    .len()
                    > 0
            );
        }
        if starter.id == "stm32f407vg" {
            let path = folder.join("memory.ld");
            fs::write(
                folder.join(project::FILE_NAME),
                "[target]\nchip='STM32F407VG'",
            )
            .unwrap();
            let text = fs::read_to_string(&path).unwrap();
            let heap = project::linker::ram::draft(&path, &text, "1K", "2K").unwrap();
            let split = project::linker::ram::split(&path, &heap, "RAM2", "8K").unwrap();
            let placed = project::linker::ram::place(&path, &split, "RAM2", "CCMRAM").unwrap();
            let placed =
                project::linker::custom::draft(&path, &placed, ".samples", Some("CCMRAM")).unwrap();
            let placed =
                project::linker::custom::draft(&path, &placed, ".lookup", Some("FLASH")).unwrap();
            let cmake = folder.join("CMakeLists.txt");
            let edited=project::compiler::patch(&cmake,&fs::read_to_string(&cmake).unwrap(),serde_json::json!({"optimization":"Os","debug":"g1","warnings":"strict","lto":true,"defines":["SEED=42"],"includes":["My headers"]})).unwrap();
            fs::write(cmake, edited).unwrap();
            fs::create_dir(folder.join("My headers")).unwrap();
            fs::write(folder.join("My headers/config.h"), "#define INIT SEED").unwrap();
            fs::write(&path, placed).unwrap();
            fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
            fs::write(
                folder.join("src/main.c"),
                r#"#include <config.h>
__attribute__((section(".samples"),used)) volatile unsigned scratch[8];
__attribute__((section(".lookup"),used)) const unsigned table[2]={12,34};
volatile unsigned seed=INIT, samples[64]; int main(void){samples[0]=seed; for(;;){}}"#,
            )
            .unwrap();
            let linked = command()
                .args(["--build", "--preset", "debug"])
                .output()
                .unwrap();
            assert!(linked.status.success(), "{linked:?}");
            let map = project::link_map::parse(
                &fs::read_to_string(folder.join("build/firmware.map")).unwrap(),
            )
            .unwrap();
            let section = |name: &str| map.sections.iter().find(|s| s.name == name).unwrap();
            assert_eq!(section(".data").address, 0x2001e000);
            assert_eq!(section(".data").load_regions, ["FLASH"]);
            assert_eq!(section(".bss").address, 0x10000000);
            assert_eq!(section(".bss").size, 256);
            assert_eq!(section(".samples").address, 0x10000100);
            assert_eq!(section(".samples").size, 32);
            assert_eq!(section(".lookup").size, 8);
            let bin = fs::read(folder.join("build/firmware.bin")).unwrap();
            let offset = (section(".lookup").address - 0x08000000) as usize;
            assert_eq!(&bin[offset..offset + 8], &[12, 0, 0, 0, 34, 0, 0, 0]);
            let commands = fs::read_to_string(folder.join("build/compile_commands.json")).unwrap();
            for flag in ["-flto", "-Os", "-g1", "-Werror", "-DSEED=42"] {
                assert!(commands.contains(flag));
            }
            for args in [
                vec!["--preset", "release"],
                vec!["--build", "--preset", "release"],
            ] {
                let out = command().args(args).output().unwrap();
                assert!(out.status.success(), "{out:?}");
            }
            assert_eq!(section(".bw_heap").address, 0x20000000);
            assert_eq!(section(".bw_stack").address, 0x2001d800);
        }
        if starter.id == "stm32f401cc" {
            for args in [
                vec!["--preset", "release"],
                vec!["--build", "--preset", "release"],
            ] {
                let output = command().args(args).output().unwrap();
                assert!(output.status.success(), "{output:?}");
            }
            let release = folder.join("build/release");
            let flags = fs::read_to_string(release.join("compile_commands.json")).unwrap();
            assert!(flags.contains("-O2"));
            assert!(release.join("firmware.elf").is_file());
            let script = folder.join("memory.ld");
            let text = fs::read_to_string(&script).unwrap();
            fs::write(&script, text.replace("LENGTH = 256K", "LENGTH = 512K")).unwrap();
            let bad = command()
                .args(["--build", "--preset", "debug"])
                .output()
                .unwrap();
            assert!(!bad.status.success());
            let log = format!(
                "{}{}",
                String::from_utf8_lossy(&bad.stdout),
                String::from_utf8_lossy(&bad.stderr)
            );
            assert!(log.contains("FLASH exceeds device limits"), "{log}");

            let moved = text.replacen(
                "ORIGIN = 0x08000000, LENGTH = 256K",
                "ORIGIN = 0x08004000, LENGTH = 240K",
                1,
            );
            fs::write(
                folder.join(project::FILE_NAME),
                "[target]\nchip='STM32F401CC'",
            )
            .unwrap();
            let reserved =
                project::preview::reserve_draft(&script, &moved, "BOOT", "0x08000000", "16K")
                    .unwrap();
            fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
            let reserved = project::linker::ram::draft(&script, &reserved, "1K", "2K").unwrap();
            fs::write(&script, &reserved).unwrap();
            let output = command()
                .args(["--build", "--preset", "debug"])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stdout).contains("BOOT:"));
            let map = fs::read_to_string(folder.join("build/firmware.map")).unwrap();
            let map = project::link_map::parse(&map).unwrap();
            assert!(
                map.sections.iter().any(|section| {
                    section.name == ".vectors" && section.address == 0x0800_4000
                })
            );
            let stack = map.sections.iter().find(|s| s.name == ".bw_stack").unwrap();
            assert_eq!((stack.address, stack.size), (0x2000_f800, 2048));
            let heap = map.sections.iter().find(|s| s.name == ".bw_heap").unwrap();
            assert_eq!(heap.size, 1024);
            assert!(heap.address.is_multiple_of(8) && heap.address + heap.size <= stack.address);
            let crowded = project::linker::ram::draft(&script, &reserved, "63K", "1K").unwrap();
            fs::write(&script, crowded).unwrap();
            fs::write(
                folder.join("src/main.c"),
                "volatile unsigned count; int main(void) { return count; }",
            )
            .unwrap();
            let failed = command()
                .args(["--build", "--preset", "debug"])
                .output()
                .unwrap();
            assert!(!failed.status.success());
            assert!(
                String::from_utf8_lossy(&failed.stdout).contains("Static data and heap overlap"),
                "{failed:?}"
            );
            let overlap = reserved.replace(
                "BOOT (!a) : ORIGIN = 0x08000000, LENGTH = 16384",
                "BOOT (!a) : ORIGIN = 0x08000000, LENGTH = 32768",
            );
            fs::write(&script, overlap).unwrap();
            let output = command()
                .args(["--build", "--preset", "debug"])
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("BOOT overlaps FLASH")
                    || String::from_utf8_lossy(&output.stderr).contains("BOOT overlaps FLASH"),
                "{output:?}"
            );
        }
    }
    fs::remove_dir_all(root).unwrap();
}

/// `objcopy` made the files in the build folder from the same program.
fn exports_equal_those_of_objcopy(folder: &Path) {
    let image = project::export::Image::for_project(folder).unwrap();
    // Unused bytes between two sections are not a part of the program.
    assert_eq!(image.gaps(), 8);
    let files = ["ours.hex", "ours.bin"].map(|name| folder.join("export").join(name));
    image.write(&files, 0).unwrap();
    let theirs = folder.join("build/firmware.bin");
    assert_eq!(fs::read(&files[1]).unwrap(), fs::read(theirs).unwrap());
    let parts = |file: &Path| probe::image::parts(file).unwrap();
    assert_eq!(parts(&files[0]), parts(&folder.join("build/firmware.hex")));
}

/// A section that does not start where the one before it ends.
fn leave_a_gap(folder: &Path) {
    let path = folder.join("memory.ld");
    let text = fs::read_to_string(&path).unwrap();
    let place = "    .ARM.exidx :";
    let marker = "    .marker (ALIGN(4) + 8) : { LONG(0x12345678) } > FLASH\n";
    let changed = text.replacen(place, &format!("{marker}{place}"), 1);
    assert_ne!(changed, text);
    fs::write(path, changed).unwrap();
}

/// The options must work with the real linker, not only look right.
#[test]
fn linker_exports_and_size_report() {
    let Some(cmake) = tools::find(Tool::Cmake, None) else {
        return eprintln!("skipped: CMake is missing");
    };
    if [Tool::Ninja, Tool::Compiler]
        .into_iter()
        .any(|tool| tools::find(tool, None).is_none())
    {
        return eprintln!("skipped: Ninja or the Arm compiler is missing");
    }
    let root = std::env::temp_dir().join(format!("blinkwright size {}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let folder = project::create_project(&root, "size", "stm32f401cc").unwrap();
    let script = folder.join("CMakeLists.txt");
    fs::write(
        folder.join("src/main.c"),
        r#"#include <math.h>
#include <stdio.h>
volatile double input = 2.0;
char text[32];
const unsigned char unused_table[1000] = {1};
int main(void) { snprintf(text, sizeof text, "%.3f", sin(input)); for (;;) {} }"#,
    )
    .unwrap();
    leave_a_gap(&folder);
    let build = |options: serde_json::Value| {
        let text = fs::read_to_string(&script).unwrap();
        fs::write(
            &script,
            project::compiler::patch(&script, &text, options).unwrap(),
        )
        .unwrap();
        let path = tools::search_path_for_builds(None);
        for args in [
            &["--preset", "debug"][..],
            &["--build", "--preset", "debug"],
        ] {
            let output = Command::new(&cmake)
                .current_dir(&folder)
                .env("PATH", &path)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        project::size::for_project(&folder).unwrap()
    };
    let output = |name: &str| folder.join("build").join(name);

    // New projects have a heap, so printf links without another option.
    let full = build(serde_json::json!({"libraries":["m"]}));
    exports_equal_those_of_objcopy(&folder);
    assert!(full.symbols.iter().any(|s| s.name == "unused_table"));
    let small = build(serde_json::json!({
        "gc_sections":true,"nano":true,"float_printf":true,"map":"cross",
        "linker_flags":["-Wl,--no-warn-rwx-segments"],
        "hex":false,"bin_fill":"FF","export_name":"app-1.2"
    }));
    assert!(small.flash < full.flash, "{} {}", small.flash, full.flash);
    assert_eq!(small.note, None);
    assert!(!small.symbols.iter().any(|s| s.name == "unused_table"));
    assert!(small.symbols.iter().any(|s| s.name == "_printf_float"));
    let main = small.symbols.iter().find(|s| s.name == "main").unwrap();
    assert_eq!(main.file.as_deref(), Some("src/main.c"));

    // The parts add up, and agree with the bytes that would be written.
    let sum: u64 = small.files.iter().map(|f| f.flash).sum();
    assert_eq!(sum, small.flash);
    let image = fs::metadata(output("app-1.2.bin")).unwrap().len();
    assert!((small.flash..small.flash + 32).contains(&image));
    let ours = project::export::Image::for_project(&folder).unwrap();
    let ours = ours.content(project::export::Format::Bin, 0xff).unwrap();
    assert_eq!(ours, fs::read(output("app-1.2.bin")).unwrap());
    let flash = small.regions.iter().find(|r| r.name == "FLASH").unwrap();
    assert_eq!((flash.used, flash.length), (small.flash, 256 * 1024));
    let ram = small.regions.iter().find(|r| r.name == "RAM").unwrap();
    assert_eq!(ram.used, small.ram);
    assert!(!output("app-1.2.hex").exists());

    let none = build(
        serde_json::json!({"map":"off","memory_usage":false,"bin":false,"gc_sections":false}),
    );
    // The old map is still there, and must not count.
    assert!(output("firmware.map").is_file());
    assert!(none.flash > 0 && output("firmware.elf").is_file());
    assert!(none.regions.is_empty() && none.note.is_some());
    fs::remove_dir_all(root).unwrap();
}

/// Downloads nothing: families without drivers on this computer are left out.
#[test]
fn builds_a_hal_project_for_each_family() {
    let Some(cmake) = tools::find(Tool::Cmake, None) else {
        return eprintln!("skipped: CMake is missing");
    };
    if [Tool::Ninja, Tool::Compiler]
        .into_iter()
        .any(|tool| tools::find(tool, None).is_none())
    {
        return eprintln!("skipped: Ninja or the Arm compiler is missing");
    }
    let root = std::env::temp_dir().join(format!("blinkwright-hal-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = tools::search_path_for_builds(None);
    let mut families = std::collections::BTreeSet::new();
    for starter in project::hal_starters() {
        let cube = starter.cube.unwrap();
        if !families.insert(cube.family) {
            continue;
        }
        if !tools::cube_available(cube.family, cube.version, cube.device) {
            eprintln!("skipped: the drivers of the {} are missing", cube.family);
            continue;
        }
        let options = project::Creation {
            light: "PB3".into(),
            ..Default::default()
        };
        let folder = options.create(&root, starter.id, starter.id).unwrap();
        // Memory from the heap, and text, need more of the C library.
        let main = fs::read_to_string(folder.join("src/main.c")).unwrap();
        let main = main.replace("int main(void)\n{", "#include <stdio.h>\n#include <stdlib.h>\nchar *volatile text;\nint main(void)\n{\n    text = malloc(24);\n    if (text) snprintf(text, 24, \"%d\", (int)half_seconds);");
        fs::write(folder.join("src/main.c"), main).unwrap();
        for args in [
            vec!["--preset", "release"],
            vec!["--build", "--preset", "release"],
        ] {
            let mut command = Command::new(&cmake);
            command.current_dir(&folder).env("PATH", &path);
            let output = command.args(args).output().unwrap();
            assert!(
                output.status.success(),
                "{}: {}{}",
                starter.id,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        // The chip takes its stack and the start of the program from here.
        let bytes = fs::read(folder.join("build/release/firmware.bin")).unwrap();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert!(
            (0x2000_0100..=0x2408_0000).contains(&word(0)),
            "{}",
            starter.id
        );
        let (program, _) = Program::load(&folder.join("build/release/firmware.elf")).unwrap();
        let start = program.symbol("Reset_Handler").unwrap() | 1;
        assert_eq!(word(4), start, "{}", starter.id);
        fs::remove_dir_all(folder).unwrap();
    }
    fs::remove_dir_all(root).unwrap();
}

/// The same few lines have to start on every core that ST uses.
#[test]
fn builds_a_project_without_drivers_for_each_family() {
    let Some(cmake) = tools::find(Tool::Cmake, None) else {
        return eprintln!("skipped: CMake is missing");
    };
    let others = [Tool::Ninja, Tool::Compiler];
    if others.map(|tool| tools::find(tool, None)).contains(&None) {
        return eprintln!("skipped: Ninja or the Arm compiler is missing");
    }
    let root = std::env::temp_dir().join(format!("blinkwright-bare-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let path = tools::search_path_for_builds(None);
    let mut families = std::collections::BTreeSet::new();
    for starter in project::starters().filter(|one| one.framework == "bare-metal") {
        if starter.emulated() || !families.insert(tools::family(starter.chip)) {
            continue;
        }
        let folder = project::create_project(&root, starter.id, starter.id).unwrap();
        for args in [
            &["--preset", "debug"][..],
            &["--build", "--preset", "debug"],
        ] {
            let mut command = Command::new(&cmake);
            command.current_dir(&folder).env("PATH", &path).args(args);
            let output = command.output().unwrap();
            let text = String::from_utf8_lossy(&output.stdout).into_owned()
                + &String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{}: {text}", starter.id);
        }
        let bytes = fs::read(folder.join("build/firmware.bin")).unwrap();
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let (program, _) = Program::load(&folder.join("build/firmware.elf")).unwrap();
        let start = program.symbol("Reset_Handler").unwrap() | 1;
        assert_eq!(word(4), start, "{}", starter.id);
        assert!(
            (0x1000_0000..0x3010_0000).contains(&word(0)),
            "{}",
            starter.id
        );
    }
    assert!(families.len() > 18, "{families:?}");
    fs::remove_dir_all(root).unwrap();
}

fn check_vectors(folder: &Path, starter: &project::Starter) {
    let program = Program::load(&folder.join("build/firmware.elf")).unwrap().0;
    let (_, bytes) = program
        .sections()
        .iter()
        .find(|(addr, _)| *addr == 0x0800_0000)
        .unwrap();
    let word = |i: usize| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap());
    let stack = match starter.chip {
        "STM32F031K6" => 0x2000_1000,
        "STM32F401CC" => 0x2001_0000,
        "STM32F401RE" | "STM32F401CE" => 0x2001_8000,
        "STM32F446RE" | "STM32F407VG" => 0x2002_0000,
        chip => panic!("add a stack check for {chip}"),
    };
    assert_eq!(word(0), stack);
    assert_eq!(word(1), program.symbol("Reset_Handler").unwrap() | 1);
    assert_eq!(word(15), program.symbol("SysTick_Handler").unwrap() | 1);
    assert_eq!(word(15) != word(2), starter.cube.is_some());
    assert_eq!(
        program.symbol("HAL_GPIO_TogglePin").is_some(),
        starter.cube.is_some()
    );
}

/// A project needs only another toolchain file to use Arm's LLVM compiler.
#[test]
fn builds_a_starter_with_llvm() {
    let wanted = [Tool::Cmake, Tool::Ninja, Tool::Llvm];
    let [Some(cmake), Some(_), Some(clang)] = wanted.map(|tool| tools::find(tool, None)) else {
        return eprintln!("skipped: CMake, Ninja or Arm's LLVM compiler is missing");
    };
    let root = std::env::temp_dir().join(format!("blinkwright LLVM {}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let folder = project::create_project(&root, "llvm", "stm32f401re").unwrap();
    // The same text as in docs/commands.md.
    let text = include_str!("../../../docs/commands.md").replace("\r\n", "\n");
    let start = "```cmake\n# arm-llvm.cmake\n";
    let (_, toolchain) = text.split_once(start).unwrap();
    let (toolchain, _) = toolchain.split_once("```").unwrap();
    fs::write(folder.join("arm-none-eabi.cmake"), toolchain).unwrap();
    for arguments in [
        &["--preset", "debug"][..],
        &["--build", "--preset", "debug"],
    ] {
        let output = Command::new(&cmake)
            .current_dir(&folder)
            .env("PATH", tools::search_path_for_builds(None))
            .env(tools::LLVM_VARIABLE, clang.parent().unwrap())
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let (program, _) = Program::load(&folder.join("build/firmware.elf")).unwrap();
    let main = program.symbol("main").unwrap();
    let place = program.location(main).unwrap();
    assert!(place.file.ends_with("src/main.c"));
    assert!(folder.join("build/firmware.bin").metadata().unwrap().len() > 512);
    let report = project::size::read(&folder.join("build/firmware.elf")).unwrap();
    assert!(report.flash > 512 && report.note.is_none(), "{report:?}");
    let names: Vec<_> = report.regions.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["FLASH", "RAM"]);
    assert!(
        report
            .files
            .iter()
            .any(|file| file.name.ends_with("main.c"))
    );
    fs::remove_dir_all(root).unwrap();
}
