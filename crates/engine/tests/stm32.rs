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
    for starter in project::STARTERS
        .iter()
        .filter(|s| s.id.starts_with("nucleo-") || s.id.starts_with("stm32"))
    {
        let folder = project::create_project(&root, starter.id, starter.id).unwrap();
        fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
        let command = || {
            let mut command = Command::new(&cmake);
            command.current_dir(&folder).env("PATH", &path);
            command
        };
        if let Some(cube) = starter.cube {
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
            if !tools::cube_available(cube.family, cube.version, cube.device) {
                eprintln!(
                    "skipped: {} requires STM32Cube{} {}",
                    starter.id, cube.family, cube.version
                );
                continue;
            }
        }
        for args in [
            vec!["--preset", "debug"],
            vec!["--build", "--preset", "debug"],
        ] {
            let build = args[0] == "--build";
            let output = command().args(args).output().unwrap();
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
        }
    }
    fs::remove_dir_all(root).unwrap();
}

fn check_vectors(folder: &Path, starter: &project::Starter) {
    let program = Program::load(&folder.join("build/firmware.elf")).unwrap();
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
        "STM32F446RE" => 0x2002_0000,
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
