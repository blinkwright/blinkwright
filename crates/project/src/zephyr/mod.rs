//! What a project of Zephyr can bring itself.

pub mod board;
pub mod images;
pub mod partitions;
pub mod radio;
pub mod slots;
pub mod twister;

/// The module of Zephyr that has this project inside, with its drivers, options
/// and boards. Zephyr finds it by itself only in a workspace of west.
pub fn module_around(project: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut above = project.ancestors().skip(1);
    if project
        .ancestors()
        .any(|f| f.join(".west/config").is_file())
    {
        return None;
    }
    let module = above.find(|folder| folder.join("zephyr/module.yml").is_file());
    module.map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::module_around;
    use std::fs;

    #[test]
    fn finds_the_module_around_a_project() {
        let name = format!("blinkwright-module-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let app = root.join("repository/app");
        fs::create_dir_all(&app).unwrap();
        assert_eq!(module_around(&app), None);
        fs::create_dir_all(root.join("repository/zephyr")).unwrap();
        fs::write(root.join("repository/zephyr/module.yml"), "").unwrap();
        assert_eq!(module_around(&app), Some(root.join("repository")));
        // West already knows it.
        fs::create_dir_all(root.join(".west")).unwrap();
        fs::write(root.join(".west/config"), "").unwrap();
        assert_eq!(module_around(&app), None);
        fs::remove_dir_all(root).unwrap();
    }
}
