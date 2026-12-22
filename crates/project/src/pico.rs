//! Projects with the SDK of the Raspberry Pi Pico.

use std::{fs, path::Path};

use crate::{Project, build::plain};

/// The SDK takes this one if nobody chooses.
const USUAL_BOARD: &str = "pico";

pub fn build_command(folder: &Path, project: &Project) -> Option<String> {
    let board = &project.target.board;
    let before = cached(folder, "PICO_BOARD");
    let mut command = "cmake -S . -B build".to_owned();
    if before.is_none() {
        command += " -G Ninja";
    }
    if !board.is_empty() {
        if !plain(board) {
            return None;
        }
        // CMake cannot go to another chip in the same folder. It then also
        // forgets which generator it used.
        if before.is_some_and(|before| before != *board) {
            command += " --fresh -G Ninja";
        }
        command += &format!(" -DPICO_BOARD={board}");
    }
    Some(command + " && cmake --build build")
}

/// Writes the program over USB while the board is in its BOOTSEL mode. A
/// running program that uses USB goes there by itself.
pub fn flash_command(folder: &Path, program: &Path) -> Option<String> {
    let file = program.strip_prefix(folder).unwrap_or(program);
    let file = file.to_str()?;
    let known = |c: char| c.is_alphanumeric() || "-_./\\: ".contains(c);
    let is_safe = !file.starts_with('-') && file.chars().all(known);
    is_safe.then(|| format!("picotool load -f -v -x \"{file}\""))
}

pub fn chip(folder: &Path) -> Option<String> {
    let project = Project::load(folder).unwrap_or_default();
    let board = Some(project.target.board).filter(|board| !board.is_empty());
    let board = board.or_else(|| cached(folder, "PICO_BOARD"));
    let board = board.or_else(|| written(folder));
    let board = board.unwrap_or_else(|| USUAL_BOARD.into());
    let boards = tools::pico_sdk().map(|sdk| tools::pico_boards(&sdk));
    let known = boards.unwrap_or_default();
    let known = known.into_iter().find(|one| one.id == board);
    let chip = known.map(|board| board.chip).or(match board.as_str() {
        "pico" | "pico_w" => Some("RP2040_M0_0"),
        "pico2" | "pico2_w" => Some("RP2350A_M33_0"),
        _ => None,
    })?;
    // The same chip can also run its RISC-V cores.
    let is_risc_v = cached(folder, "PICO_PLATFORM").is_some_and(|name| name == "rp2350-riscv");
    Some(match is_risc_v {
        true => chip.replace("_M33_", "_RV32_"),
        false => chip.into(),
    })
}

/// What the last build was made with.
fn cached(folder: &Path, name: &str) -> Option<String> {
    let text = fs::read_to_string(folder.join("build/CMakeCache.txt")).ok()?;
    let value = text.lines().find_map(|line| {
        let (_, value) = line
            .strip_prefix(name)?
            .strip_prefix(':')?
            .split_once('=')?;
        Some(value.trim().to_owned())
    });
    value.filter(|value| !value.is_empty())
}

/// The board in a line such as `set(PICO_BOARD pico2 CACHE STRING "")`.
fn written(folder: &Path) -> Option<String> {
    let text = fs::read_to_string(folder.join("CMakeLists.txt")).ok()?;
    let name = text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("set(PICO_BOARD")?;
        let name = rest.split([' ', ')']).find(|word| !word.is_empty())?;
        Some(name.trim_matches('"').to_owned())
    });
    name.filter(|name| plain(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{System, program_file, resolve_program, system, tests::folder};

    #[test]
    fn builds_for_a_board_of_the_pico_sdk() {
        let folder = folder("pico");
        let write = |name: &str, text: &str| {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "CMakeLists.txt",
            "set(PICO_BOARD pico2 CACHE STRING \"\")\ninclude(pico_sdk_import.cmake)\n",
        );
        assert_eq!(system(&folder), System::Pico);
        let mut project = Project::default();
        let command = |project: &Project| crate::build_command(&folder, project);
        assert_eq!(
            command(&project).as_deref(),
            Some("cmake -S . -B build -G Ninja && cmake --build build")
        );
        assert_eq!(project.chip(&folder), "RP2350A_M33_0");

        write(
            "build/CMakeCache.txt",
            "PICO_BOARD:STRING=pico2\nPICO_PLATFORM:STRING=rp2350-riscv\n",
        );
        assert_eq!(project.chip(&folder), "RP2350A_RV32_0");
        project.target.board = "pico".into();
        assert_eq!(
            command(&project).as_deref(),
            Some("cmake -S . -B build --fresh -G Ninja -DPICO_BOARD=pico && cmake --build build")
        );
        project.target.board = "a;b".into();
        assert_eq!(command(&project), None);

        // The loader of the RP2040 is a part of the program.
        write("build/pico-sdk/src/rp2040/boot_stage2/bs2_default.elf", "");
        write("build/app/blink.elf", "");
        project.target.board.clear();
        let program = folder.join("build/app/blink.elf");
        assert_eq!(program_file(&folder, &project), Some(program.clone()));
        assert_eq!(
            flash_command(&folder, &program).as_deref(),
            Some("picotool load -f -v -x \"build/app/blink.elf\"")
        );
        assert_eq!(flash_command(&folder, Path::new("a$(b).elf")), None);
        write("build/other.elf", "");
        assert!(resolve_program(&folder, &project).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
