//! Finds the description of a chip among many files.

use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
};

/// The file that fits best. In names such as `STM32L4x5`, an `x` stands for
/// any character, and `STM32H745_CM7` names one of two cores.
pub fn best_file<'a>(chip: &str, files: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    let chip = chip.to_uppercase();
    files
        .into_iter()
        .filter_map(|file| Some((score(&chip, file)?, file)))
        // The first of equal ones, which is the newest.
        .min_by_key(|(score, _)| Reverse(*score))
        .map(|(_, file)| file.clone())
}

fn score(chip: &str, file: &Path) -> Option<(usize, u32)> {
    let stem = file.file_stem()?.to_str()?;
    let (pattern, core) = stem.split_once('_').unwrap_or((stem, ""));
    let mut letters = chip.chars();
    let mut exact = 0;
    for wanted in pattern.chars() {
        let letter = letters.next()?;
        if wanted.to_ascii_uppercase() == letter {
            exact += 1;
        } else if wanted != 'x' {
            return None;
        }
    }
    // Too short a name fits everything.
    let main_core = match core.to_uppercase().as_str() {
        "CM0P" | "CM0+" | "CM0" => 0,
        "CM4" => 1,
        _ => 2,
    };
    let is_enough = exact >= 7 || matches!(pattern, "RP2040" | "RP2350");
    is_enough.then_some((exact, main_core))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::best_file;

    #[test]
    fn finds_the_file_of_a_chip() {
        let files = [
            "STM32F405",
            "STM32F407",
            "STM32F0x1",
            "STM32L4x5",
            "STM32L476",
            "STM32H745_CM4",
            "STM32H745_CM7",
            "STM32WL5x_CM0P",
            "STM32WL5x_CM4",
            "RP2350",
        ]
        .map(|name| PathBuf::from(format!("/svd/{name}.svd")));
        let find = |chip| {
            let file = best_file(chip, &files)?;
            Some(file.file_stem()?.to_str()?.to_owned())
        };
        for (chip, file) in [
            ("STM32F407VG", "STM32F407"),
            ("stm32f407", "STM32F407"),
            ("STM32F071CB", "STM32F0x1"),
            ("STM32L475VG", "STM32L4x5"),
            ("STM32L476RG", "STM32L476"),
            ("STM32H745ZI", "STM32H745_CM7"),
            ("STM32WL55JC", "STM32WL5x_CM4"),
            ("RP2350A_M33_0", "RP2350"),
        ] {
            assert_eq!(find(chip).as_deref(), Some(file), "{chip}");
        }
        assert_eq!(find("STM32F103C8"), None);
        assert_eq!(find("STM32F4"), None);
    }
}
