//! Guesses the chip from files that other tools leave in a project.

use crate::system::{self, system};

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Larger files are never project descriptions.
const LARGEST: u64 = 2_000_000;
const MOST_FILES: usize = 2000;

/// The name of the chip that a project is made for, in the form that probes
/// use, for example `STM32F407VG`.
pub fn suggest_chip(folder: &Path) -> Option<String> {
    if let Some(chip) = system::chip(folder, system(folder)) {
        return Some(chip);
    }
    if let Some(info) = crate::cubemx::inspect(folder).ok()? {
        return Some(info.chip);
    }
    let mut files = Vec::new();
    collect(folder, 3, &mut files);
    // The best source first. Compiler options know only the family.
    let nested: std::collections::BTreeSet<_> = files
        .iter()
        .filter(|file| {
            file.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ioc"))
        })
        .map(|file| crate::cubemx::read_chip(file))
        .collect::<Result<_, _>>()
        .ok()?;
    if !nested.is_empty() {
        return (nested.len() == 1).then(|| nested.into_iter().next().unwrap());
    }
    let sources: [fn(&str) -> bool; 2] = [
        |name| name == ".cproject",
        |name| {
            matches!(
                name,
                "CMakeLists.txt" | "Makefile" | "makefile" | "GNUmakefile"
            ) || name.ends_with(".cmake")
        },
    ];
    let name = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let read = |path: &PathBuf| {
        let small = fs::metadata(path).is_ok_and(|data| data.len() < LARGEST);
        small.then(|| fs::read_to_string(path).ok()).flatten()
    };
    let inside = |source: fn(&str) -> bool| {
        let matching = files.iter().filter(move |path| source(&name(path)));
        matching.filter_map(read).flat_map(|text| names(&text))
    };
    let scripts = files.iter().map(name);
    let scripts = scripts
        .filter(|name| name.to_ascii_lowercase().ends_with(".ld"))
        .flat_map(|name| names(&name));
    let all: Vec<_> = inside(sources[0])
        .chain(scripts)
        .chain(inside(sources[1]))
        .collect();
    let complete = |name: &&String| name.len() == 11 || name.starts_with("nRF");
    let complete = all.iter().find(complete);
    complete.or(all.iter().max_by_key(|n| n.len())).cloned()
}

fn collect(folder: &Path, depth: u32, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if files.len() >= MOST_FILES {
            return;
        }
        if kind.is_file() {
            files.push(entry.path());
        } else if kind.is_dir() && depth > 0 {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with('.') && !matches!(&*name, "build" | "Build" | "Drivers") {
                collect(&entry.path(), depth - 1, files);
            }
        }
    }
}

/// All chips named in a text.
fn names(text: &str) -> Vec<String> {
    let mut names = stm32(text);
    names.extend(nordic(text));
    names
}

/// `STM32F407VGTx` is the F407VG in the package T.
fn stm32(text: &str) -> Vec<String> {
    let upper = text.to_ascii_uppercase();
    let mut names = Vec::new();
    for (start, _) in upper.match_indices("STM32") {
        let end = upper[start..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .map_or(upper.len(), |length| start + length);
        let mut name = &upper[start..end];
        // Places where any letter may stand.
        if let Some(open) = name[5..].find('X') {
            name = &name[..5 + open];
        }
        name = &name[..name.len().min(11)];
        // A line such as STM32F4 does not name a chip.
        let letters = name.as_bytes();
        if name.len() >= 9 && letters[5].is_ascii_alphabetic() && letters[6].is_ascii_digit() {
            names.push(name.to_owned());
        }
    }
    names
}

/// `nrf52840_xxaa`, or only `nrf52840` in the name of a board or a file. The
/// result has the form that J-Link wants.
fn nordic(text: &str) -> Vec<String> {
    let upper = text.to_ascii_uppercase();
    let mut names = Vec::new();
    for (start, _) in upper.match_indices("NRF5") {
        let rest = &upper[start + 3..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let (name, rest) = rest.split_at(end);
        let rest = rest.strip_prefix('_').unwrap_or_default();
        let digits = name.bytes().all(|letter| letter.is_ascii_digit());
        names.push(match name {
            "5340" if rest.starts_with("CPUNET") || rest.starts_with("NETWORK") => {
                "nRF5340_xxAA_NET".into()
            }
            "5340" => "nRF5340_xxAA_APP".into(),
            "54L05" | "54L10" | "54L15" => format!("nRF{name}_M33"),
            // The variants differ in the size of their memory.
            _ if digits && name.len() == 5 => {
                let variant = rest.get(..4).filter(|v| v.starts_with("XXA"));
                format!(
                    "nRF{name}_xxA{}",
                    variant.map_or("A", |variant| &variant[3..])
                )
            }
            _ => continue,
        });
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    #[test]
    fn reads_names_in_all_forms() {
        let one = |text: &str| names(text).pop();
        assert_eq!(
            one("Mcu.UserName=STM32F407VGTx").as_deref(),
            Some("STM32F407VG")
        );
        assert_eq!(one("-DSTM32F407xx").as_deref(), Some("STM32F407"));
        assert_eq!(
            one("stm32h743zitx_flash.ld").as_deref(),
            Some("STM32H743ZI")
        );
        assert_eq!(one("-DNRF52840_XXAA").as_deref(), Some("nRF52840_xxAA"));
        assert_eq!(one("nrf51822_xxac.ld").as_deref(), Some("nRF51822_xxAC"));
        assert_eq!(
            one("set(BOARD nrf52dk_nrf52832)").as_deref(),
            Some("nRF52832_xxAA")
        );
        assert_eq!(
            one("nrf5340dk/nrf5340/cpuapp").as_deref(),
            Some("nRF5340_xxAA_APP")
        );
        assert_eq!(one("nrf54l15dk").as_deref(), None);
        assert_eq!(
            one("nrf54l15dk/nrf54l15/cpuapp").as_deref(),
            Some("nRF54L15_M33")
        );
        assert_eq!(one("#include <nrf52.h>"), None);
        assert_eq!(one("the STM32F4 series, stm32f4xx_hal.h"), None);
    }

    #[test]
    fn prefers_complete_names() {
        let folder = folder("chip");
        assert_eq!(suggest_chip(&folder), None);
        fs::write(
            folder.join("CMakeLists.txt"),
            "add_definitions(-DSTM32F407xx)",
        )
        .unwrap();
        assert_eq!(suggest_chip(&folder).as_deref(), Some("STM32F407"));
        fs::write(folder.join("STM32F407VGTX_FLASH.ld"), "").unwrap();
        assert_eq!(suggest_chip(&folder).as_deref(), Some("STM32F407VG"));
        fs::write(folder.join("board.ioc"), "Mcu.CPN=STM32F405RGT6\n").unwrap();
        assert_eq!(suggest_chip(&folder).as_deref(), Some("STM32F405RG"));
        fs::remove_dir_all(folder).unwrap();
    }
}
