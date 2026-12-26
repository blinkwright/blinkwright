//! The project file of the open folder, shared by the window and the dialogs.

use std::path::{Path, PathBuf};

use gpui_kit::{Context, EventEmitter};
use project::Project;

/// Why the file could not be read or written.
pub struct ProjectProblem(pub String);

#[derive(Default)]
pub struct ProjectFile {
    folder: Option<PathBuf>,
    project: Project,
    exists: bool,
}

impl EventEmitter<ProjectProblem> for ProjectFile {}

impl ProjectFile {
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn get(&self) -> &Project {
        &self.project
    }

    /// Whether the folder has been set up for debugging.
    pub fn exists(&self) -> bool {
        self.exists
    }

    pub fn open(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.folder = Some(folder.to_owned());
        self.project = Project::default();
        self.exists = false;
        self.reload(cx);
        cx.notify();
    }

    /// Reads the file again. Other programs can change it, or the user in a
    /// normal editor.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        let exists = Project::exists(folder);
        match Project::load(folder).map(|project| with_only_board(folder, project)) {
            Ok(project) if project != self.project || exists != self.exists => {
                self.project = project;
                self.exists = exists;
                cx.notify();
            }
            Ok(_) => {}
            Err(error) => cx.emit(ProjectProblem(problem(&error))),
        }
    }

    pub fn import_cube(&mut self, chip: &str, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        match project::cubemx::import(folder, chip) {
            Ok(_) => self.reload(cx),
            Err(error) => cx.emit(ProjectProblem(error)),
        }
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Project), cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        let mut project = self.project.clone();
        change(&mut project);
        if project == self.project && self.exists {
            return;
        }
        match project.save(folder) {
            Ok(()) => {
                self.project = project;
                self.exists = true;
            }
            Err(error) => cx.emit(ProjectProblem(problem(&error))),
        }
        cx.notify();
    }
}

fn problem(error: &std::io::Error) -> String {
    let why = storage::explain(error);
    // Mistakes in the file name it already.
    match why.starts_with(project::FILE_NAME) {
        true => why,
        false => format!("Cannot use {}. {why}", project::FILE_NAME),
    }
}

/// An old project of Zephyr with one board of its own needs no setup. The file
/// gets the board only when the user changes something.
fn with_only_board(folder: &Path, mut project: Project) -> Project {
    if !project.has_target() && project::system(folder) == project::System::Zephyr {
        project.target.board = project::zephyr::board::only(folder).unwrap_or_default();
    }
    project
}

#[cfg(test)]
mod tests {
    use super::with_only_board;
    use project::Project;

    #[test]
    fn an_old_zephyr_project_needs_no_setup() {
        let name = format!("blinkwright-old-zephyr-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let board = folder.join("boards/ACME/mine");
        std::fs::create_dir_all(&board).unwrap();
        std::fs::write(folder.join("CMakeLists.txt"), "find_package(Zephyr)\n").unwrap();
        std::fs::write(board.join("board.yml"), "board:\n  name: mine\n").unwrap();
        std::fs::write(board.join("mine.yml"), "identifier: mine/nrf52810\n").unwrap();
        let found = with_only_board(&folder, Project::default());
        assert_eq!(found.target.board, "mine/nrf52810");
        assert!(!Project::exists(&folder));

        let mut chosen = Project::default();
        chosen.target.board = "nrf52dk/nrf52832".into();
        let kept = with_only_board(&folder, chosen.clone());
        assert_eq!(kept.target.board, chosen.target.board);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
