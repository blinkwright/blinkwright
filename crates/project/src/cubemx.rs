//! Read a single CubeMX project without running its build or changing vendor files.
use std::{collections::BTreeSet, fs, io::Read as _, path::Path};

use serde::Serialize;

use crate::{FILE_NAME, Project, System};

#[derive(Clone, Debug, Serialize)]
pub struct CubeMx {
    pub file: String,
    pub chip: String,
    pub build_command: Option<String>,
    pub configured: bool,
    /// The folder in this one that STM32CubeMX2 made for CMake. It is the one
    /// to open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export: Option<String>,
}

pub fn inspect(folder: &Path) -> Result<Option<CubeMx>, String> {
    if let Some(info) = crate::cubemx2::inspect(folder)? {
        return Ok(Some(info));
    }
    let mut selected = None;
    for entry in fs::read_dir(folder).map_err(|e| storage::explain(&e))? {
        let entry = entry.map_err(|e| storage::explain(&e))?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ioc"))
        {
            continue;
        }
        if !entry
            .file_type()
            .map_err(|e| storage::explain(&e))?
            .is_file()
        {
            return Err("Open the folder containing the original .ioc file.".into());
        }
        if selected.replace(path).is_some() {
            return Err("Several .ioc files found. Open a single CubeMX project or choose the chip manually.".into());
        }
    }
    let Some(path) = selected else {
        return Ok(None);
    };
    let chip = read_chip(&path)?;
    if crate::system(folder) != System::Other {
        return Err("The build uses another framework. Check the project folder.".into());
    }
    Ok(Some(CubeMx {
        file: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        chip,
        build_command: if folder.join("CMakeLists.txt").is_file() {
            crate::build_command(folder, &Project::default())
        } else {
            None
        },
        configured: Project::exists(folder),
        export: None,
    }))
}

/// The part of an order number such as `STM32F401RET6` that a probe needs.
pub(super) fn part_number(value: &str) -> Option<String> {
    // Mcu.Name may describe a range such as STM32F401R(D-E)Tx.
    let value = value.trim().to_ascii_uppercase();
    if !value.starts_with("STM32") || !value.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    // The families WB, WL and WBA have longer names.
    let series = match value.get(5..8)? {
        "WBA" => 3,
        name if name.starts_with("WB") || name.starts_with("WL") => 2,
        _ => 1,
    };
    let chip = value.get(..11.max(9 + series))?;
    let code = &chip.as_bytes()[5..];
    let is_precise = code[0].is_ascii_alphabetic()
        && code[series].is_ascii_digit()
        && !code.contains(&b'X')
        && code[code.len() - 2].is_ascii_alphabetic();
    is_precise.then(|| chip.to_owned())
}

pub(super) fn read_chip(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|e| storage::explain(&e))?;
    let mut bytes = Vec::new();
    const MAX: u64 = 2_000_000;
    file.take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX {
        return Err("The .ioc file exceeds 2 MB. Select a chip manually.".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut chips = BTreeSet::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !matches!(
            key.trim(),
            "Mcu.CPN" | "Mcu.UserName" | "Mcu.Name" | "ProjectManager.DeviceId"
        ) {
            continue;
        }
        chips.extend(part_number(value));
    }
    match chips.len() {
        1 => Ok(chips.pop_first().unwrap()),
        0 => Err("No precise STM32 part number in the .ioc file. Check Mcu.CPN or select the chip manually.".into()),
        _ => Err("Conflicting MCU fields in the .ioc file. Check the target in CubeMX before importing.".into()),
    }
}

pub fn import(folder: &Path, expected: &str) -> Result<CubeMx, String> {
    let mut info = inspect(folder)?.ok_or("Open the folder containing the CubeMX .ioc file.")?;
    if !expected.eq_ignore_ascii_case(&info.chip) {
        return Err(format!(
            "The .ioc file specifies {}. Check the chip before importing.",
            info.chip
        ));
    }
    if info.configured {
        return Err(
            "This folder already has blinkwright.toml. Review the existing project settings."
                .into(),
        );
    }
    if let Some(export) = &info.export {
        return Err(format!(
            "Open the folder {export}, which is the CMake project."
        ));
    }
    if info.build_command.is_none() {
        return Err("Generate the CMake project in CubeMX, then import this folder again.".into());
    }
    configure(folder, &info.chip)?;
    info.configured = true;
    Ok(info)
}

/// Writes which chip the project is for.
pub fn configure(folder: &Path, chip: &str) -> Result<(), String> {
    let mut project = Project::default();
    project.target.chip = chip.to_owned();
    let text = toml::to_string_pretty(&project).map_err(|e| e.to_string())?;
    storage::create(&folder.join(FILE_NAME), &text)
        .map_err(|e| format!("Cannot create {FILE_NAME}. {}", storage::explain(&e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{suggest_chip, tests::folder};

    #[test]
    fn reads_the_part_from_an_order_number() {
        let part = |name: &str| part_number(name);
        for (name, chip) in [
            ("STM32F401RET6", "STM32F401RE"),
            ("STM32WB55RGV6", "STM32WB55RG"),
            ("STM32WL55JCIx", "STM32WL55JC"),
            ("STM32WBA55CGU6", "STM32WBA55CG"),
        ] {
            assert_eq!(part(name).as_deref(), Some(chip));
        }
        for name in ["STM32F401R(D-E)Tx", "STM32F4", "STM32F401xE", "STM32WBA"] {
            assert_eq!(part(name), None, "{name}");
        }
    }

    #[test]
    fn imports_only_unambiguous_metadata_and_preserves_every_existing_file() {
        let dir = folder("cubemx");
        let input = dir.join("motor.ioc");
        let settings = "# STM32F446RET6\r\nMcu.Name=STM32F401R(D-E)Tx\r\nMcu.CPN=STM32F401RET6\r\nMcu.UserName=STM32F401RETx\r\n";
        fs::write(&input, settings).unwrap();
        assert_eq!(suggest_chip(&dir).as_deref(), Some("STM32F401RE"));
        assert!(import(&dir, "STM32F401RE").is_err());

        fs::write(dir.join("CMakePresets.json"),r#"{"configurePresets":[{"name":"Debug"}],"buildPresets":[{"name":"Debug","configurePreset":"Debug"}]}"#).unwrap();
        assert!(import(&dir, "STM32F401RE").is_err());
        fs::write(dir.join("CMakeLists.txt"), "project(motor)").unwrap();
        let info = inspect(&dir).unwrap().unwrap();
        assert_eq!(
            info.build_command.as_deref(),
            Some("cmake --preset Debug && cmake --build --preset Debug")
        );
        assert!(import(&dir, "STM32F446RE").is_err());
        assert!(!Project::exists(&dir));
        let other = dir.join("other.ioc");
        fs::write(&other, "Mcu.CPN=STM32F031K6T6").unwrap();
        assert!(inspect(&dir).is_err() && suggest_chip(&dir).is_none());
        fs::remove_file(other).unwrap();
        fs::write(&input, format!("{settings}Mcu.CPN=STM32F446RET6")).unwrap();
        assert!(import(&dir, "STM32F401RE").is_err());
        assert!(suggest_chip(&dir).is_none());
        fs::write(&input, settings).unwrap();
        import(&dir, "STM32F401RE").unwrap();
        assert_eq!(Project::load(&dir).unwrap().target.chip, "STM32F401RE");
        fs::write(dir.join(FILE_NAME), "# preserve me").unwrap();
        assert!(import(&dir, "STM32F401RE").is_err());
        assert_eq!(
            fs::read_to_string(dir.join(FILE_NAME)).unwrap(),
            "# preserve me"
        );
        assert_eq!(fs::read_to_string(&input).unwrap(), settings);
        fs::remove_dir_all(dir).unwrap();
    }
}
