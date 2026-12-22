//! Check the same local package and patch level as the generated CMake project.
use std::{
    env, fs,
    io::Read as _,
    path::{Path, PathBuf},
};

pub fn cube_available(family: &str, version: &str, device: &str) -> bool {
    cube_root(family, version, device).is_some()
}

pub fn cube_root(family: &str, version: &str, device: &str) -> Option<PathBuf> {
    let custom = env::var_os(format!("STM32CUBE_{family}_ROOT"))
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let default = || {
        Some(
            env::home_dir()?
                .join("STM32Cube/Repository")
                .join(format!("STM32Cube_FW_{family}_V{version}")),
        )
    };
    custom
        .or_else(default)
        .filter(|root| root.is_absolute() && matches_package(root, family, version, device))
}

fn matches_package(root: &Path, family: &str, version: &str, device: &str) -> bool {
    let Ok(file) = fs::File::open(root.join("package.xml")) else {
        return false;
    };
    let mut buffer = Vec::new();
    if file.take(16384).read_to_end(&mut buffer).is_err() {
        return false;
    }
    let text = String::from_utf8_lossy(&buffer);
    let get = |key| {
        let start = format!("{key}=\"FW.{family}.");
        Some(text.split_once(&start)?.1.split_once('"')?.0)
    };
    if get("Patch").or_else(|| get("Release")) != Some(version) {
        return false;
    }
    let lower = family.to_ascii_lowercase();
    let drivers = root.join("Drivers");
    let hal = drivers.join(format!("STM32{family}xx_HAL_Driver"));
    let cmsis = drivers.join("CMSIS");
    let chip = cmsis.join(format!("Device/ST/STM32{family}xx"));
    let core = if family == "F0" { "cm0" } else { "cm4" };
    cmsis.join(format!("Include/core_{core}.h")).is_file()
        && chip
            .join(format!("Include/{}.h", device.to_ascii_lowercase()))
            .is_file()
        && chip
            .join(format!("Source/Templates/system_stm32{lower}xx.c"))
            .is_file()
        && hal.join(format!("Inc/stm32{lower}xx_hal.h")).is_file()
        && ["", "_cortex", "_gpio"].iter().all(|suffix| {
            hal.join(format!("Src/stm32{lower}xx_hal{suffix}.c"))
                .is_file()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_patch_level_and_missing_components() {
        let root = env::temp_dir().join(format!("blinkwright-cube-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("package.xml"),
            r#"<PackDescription Release="FW.F4.1.28.0" Patch="FW.F4.1.28.3"/>"#,
        )
        .unwrap();
        let check = |version| matches_package(&root, "F4", version, "STM32F401xE");
        assert!(!check("1.28.3"));
        for file in [
            "CMSIS/Include/core_cm4.h",
            "CMSIS/Device/ST/STM32F4xx/Include/stm32f401xe.h",
            "CMSIS/Device/ST/STM32F4xx/Source/Templates/system_stm32f4xx.c",
            "STM32F4xx_HAL_Driver/Inc/stm32f4xx_hal.h",
            "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal.c",
            "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal_cortex.c",
            "STM32F4xx_HAL_Driver/Src/stm32f4xx_hal_gpio.c",
        ] {
            let path = root.join("Drivers").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        assert!(!check("1.28.0"));
        assert!(check("1.28.3"));
        fs::remove_dir_all(root).unwrap();
    }
}
