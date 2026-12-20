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
        match Project::load(folder) {
            Ok(project) if project != self.project || exists != self.exists => {
                self.project = project;
                self.exists = exists;
                cx.notify();
            }
            Ok(_) => {}
            Err(error) => cx.emit(ProjectProblem(error.to_string())),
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
            Err(error) => cx.emit(ProjectProblem(error.to_string())),
        }
        cx.notify();
    }
}
