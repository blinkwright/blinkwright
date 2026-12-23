//! Which source files of a project a program has written, and not the user.

use std::path::Path;

use crate::cubemx2::Written;

/// The beginning of `startup.c` in our own starters.
const STARTUP: &str = "extern uint32_t _stack_top, _data_start, _data_end, _data_load";

pub struct Generated<'a> {
    folder: &'a Path,
    /// The list of an export of STM32CubeMX2.
    written: Option<Written>,
    is_cubemx: bool,
}

impl<'a> Generated<'a> {
    pub fn of(folder: &'a Path) -> Self {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut kinds = entries.filter_map(|entry| entry.path().extension().map(ToOwned::to_owned));
        Self {
            folder,
            written: Written::load(folder),
            is_cubemx: kinds.any(|kind| kind.eq_ignore_ascii_case("ioc")),
        }
    }

    /// `file` is seen from the project. Files where CubeMX leaves places for
    /// code of the user belong to the user, except for those that nobody edits.
    pub fn has(&self, file: &str) -> bool {
        let file = file.replace('\\', "/");
        let name = file.rsplit('/').next().unwrap_or(&file);
        if self.written.as_ref().is_some_and(|all| all.owns(&file)) {
            return true;
        }
        if name.starts_with("stm32") && name.ends_with("_hal_conf.h") {
            return true;
        }
        if self.is_cubemx {
            return ["syscalls.c", "sysmem.c"].contains(&name)
                || name.starts_with("system_stm32")
                || name.starts_with("startup_stm32");
        }
        name == "startup.c"
            && std::fs::read_to_string(self.folder.join(&file))
                .is_ok_and(|text| text.contains(STARTUP))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    #[test]
    fn tells_generated_files_from_those_of_the_user() {
        let root = folder("generated");
        let path = crate::create_project(&root, "own", "nucleo-f401re-hal").unwrap();
        let own = Generated::of(&path);
        assert!(own.has("src/startup.c") && own.has("src/stm32f4xx_hal_conf.h"));
        assert!(!own.has("src/main.c") && !own.has("src/syscalls.c"));
        std::fs::write(path.join("src/startup.c"), "void Reset_Handler(void) {}").unwrap();
        assert!(!own.has("src/startup.c"), "written by the user");

        std::fs::write(path.join("motor.ioc"), "").unwrap();
        let cube = Generated::of(&path);
        assert!(cube.has("Core/Src/syscalls.c") && cube.has("Src/system_stm32f4xx.c"));
        assert!(!cube.has("Core/Src/main.c") && !cube.has("Core/Src/stm32f4xx_it.c"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
