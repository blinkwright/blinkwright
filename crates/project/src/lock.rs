//! Which tools the project's build uses. Unlocked projects keep normal discovery.
use crate::System;
use std::{fs, io, path::Path};
use tools::{
    Tool,
    lock::{Lock, Resolved},
};

/// The files that choose the compiler of a project for CMake.
pub fn cmake(folder: &Path) -> String {
    let mut text = String::new();
    for place in [folder.to_owned(), folder.join("cmake")] {
        let files = fs::read_dir(place).into_iter().flatten().flatten();
        for path in files.map(|file| file.path()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let fits = name.ends_with(".cmake")
                || matches!(name.as_ref(), "CMakeLists.txt" | "CMakePresets.json");
            if fits {
                text += &fs::read_to_string(&path).unwrap_or_default();
            }
        }
    }
    text
}

/// CubeMX writes files for two compilers, and GCC is the one it uses first.
pub fn compiler_in(text: &str) -> Option<Tool> {
    if text.contains("arm-none-eabi") {
        return Some(Tool::Compiler);
    }
    (text.contains("clang") && !text.contains("starm-clang")).then_some(Tool::Llvm)
}

fn required(folder: &Path) -> io::Result<Vec<Tool>> {
    let mut list = match crate::system(folder) {
        System::Zephyr => vec![Tool::Zephyr, Tool::Cmake, Tool::Ninja],
        System::Pico => vec![Tool::PicoSdk, Tool::Compiler, Tool::Cmake, Tool::Ninja],
        System::EspIdf => vec![Tool::EspIdf, Tool::Cmake, Tool::Ninja],
        System::Other if folder.join("CMakeLists.txt").is_file() => {
            let mut list = vec![Tool::Cmake, Tool::Ninja];
            list.extend(compiler_in(&cmake(folder)));
            list
        }
        System::Other if crate::makefile::file(folder).is_some() => vec![Tool::Compiler],
        _ => {
            return Err(io::Error::other(
                "Open a CMake, make, Pico SDK, Zephyr or ESP-IDF project first.",
            ));
        }
    };
    if list.contains(&Tool::Zephyr) && tools::needs_riscv(folder) && tools::can_have_riscv(folder) {
        list.push(Tool::ZephyrCompilers);
    }
    Ok(list)
}

pub fn create(folder: &Path, compiler: Option<&Path>) -> io::Result<Lock> {
    let mut list = required(folder)?;
    if list.contains(&Tool::PicoSdk) && tools::wants_pico_tools(tools::pico_sdk().as_deref()) {
        list.push(Tool::PicoTools);
    }
    Lock::create(folder, &list, compiler)
}

pub fn check(folder: &Path, lock: &Lock, compiler: Option<&Path>) -> io::Result<Resolved> {
    for tool in required(folder)? {
        if !lock.tools.iter().any(|entry| entry.tool == tool) {
            return Err(io::Error::other(format!(
                "blinkwright.lock does not include {}. Save a new lock for this project.",
                tool.name()
            )));
        }
    }
    lock.resolve(folder, compiler)
}
