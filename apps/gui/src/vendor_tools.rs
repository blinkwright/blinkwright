//! Opens files of CubeMX, Keil and IAR in their own programs, and lets
//! CubeMX generate its code again.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{WindowExt as _, notification::Notification},
    *,
};

use crate::{
    files, git,
    question::{Answer, Question, Tone},
    workbench::{Side, Workbench},
};

fn kind(path: &Path) -> String {
    let kind = path.extension().unwrap_or_default();
    kind.to_string_lossy().to_ascii_lowercase()
}

pub(crate) fn can_generate(path: &Path) -> bool {
    ["ioc", "ioc2"].contains(&kind(path).as_str())
}

/// Opens its window without a project.
pub(crate) fn open_cubemx(window: &mut Window, cx: &mut App) {
    let program = client::cubemx::find_program(false);
    let started = program
        .and_then(|program| tools::start(&program).map_err(|error| storage::explain(&error)));
    if let Err(why) = started {
        window.push_notification(Notification::error(why), cx);
    }
}

impl Workbench {
    /// The program that the user chose for such files, or CubeMX for its own.
    /// `None` leaves the choice to the system.
    fn application(&self, path: &Path) -> Option<PathBuf> {
        let chosen = self.history.applications.get(&kind(path)).cloned();
        let chosen = chosen.filter(|program| program.exists());
        chosen.or_else(|| (kind(path) == "ioc").then(tools::cube_mx).flatten())
    }

    pub(crate) fn open_external_label(&self, path: &Path) -> String {
        let Some(program) = self.application(path) else {
            return "Open in its application".into();
        };
        let name = program.file_stem().unwrap_or_default().to_string_lossy();
        format!("Open in {name}")
    }

    /// A program reads the file from the disk, so it must be as in the editor.
    fn is_ready_for_others(
        &self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let problem = if self.documents.iter().any(|d| d.is(path) && d.modified) {
            "Save your changes before opening the file externally."
        } else if !files::external_project(path) || !path.is_file() || path.is_symlink() {
            "Choose the original vendor project file."
        } else {
            return true;
        };
        window.push_notification(Notification::error(problem), cx);
        false
    }

    pub(crate) fn open_external(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_ready_for_others(&path, window, cx) {
            return;
        }
        let Some(program) = self.application(&path) else {
            return cx.open_with_system(&path);
        };
        if let Err(error) = tools::open_with(&program, &path) {
            let text = format!(
                "{} does not start. {}",
                program.display(),
                storage::explain(&error)
            );
            window.push_notification(Notification::error(text), cx);
        }
    }

    pub(crate) fn choose_application(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_ready_for_others(&path, window, cx) {
            return;
        }
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open with".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await
                && let Some(program) = paths.pop()
            {
                this.update_in(cx, |this, window, cx| {
                    this.remember_application(&path, program);
                    this.open_external(path, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    pub(crate) fn remember_application(&mut self, path: &Path, program: PathBuf) {
        self.history.applications.insert(kind(path), program);
        self.save_history();
    }

    /// The file of CubeMX can lie beside the open folder.
    pub(crate) fn generate_cube(
        &mut self,
        _: &crate::GenerateCube,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self.folder.clone();
        let file = folder.and_then(|folder| {
            let info = project::cubemx::inspect(&folder).ok()??;
            Some(folder.join(info.file)).filter(|file| can_generate(file))
        });
        match file.and_then(|file| dunce::canonicalize(file).ok()) {
            Some(file) => self.ask_to_generate(file, window, cx),
            None => {
                let why = "This project has no .ioc or .ioc2 file of CubeMX.";
                window.push_notification(Notification::error(why), cx);
            }
        }
    }

    pub(crate) fn ask_to_generate(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_second = kind(&path) == "ioc2";
        if let Err(why) = client::cubemx::find_program(is_second) {
            return window.push_notification(Notification::error(why), cx);
        }
        let program = if is_second {
            "STM32CubeMX2"
        } else {
            "STM32CubeMX"
        };
        let folder = path.parent().unwrap_or(Path::new("")).to_owned();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let question = Question::new("Generate the code of CubeMX again?").lead(format!(
            "{program} writes its files as {name} describes them."
        ));
        let question = match is_second {
            true => question.note(
                Tone::Safe,
                "Files that you changed stay as they are",
                "They then miss what is new in the project of CubeMX.",
            ),
            false => question.note(
                Tone::Danger,
                "Code outside of USER CODE is lost",
                "Also the USER CODE places of features that are switched off now.",
            ),
        };
        let state = self.git.read(cx);
        let changes = state.snapshot().changes.len();
        let question = match state.repository() {
            None => question.note(
                Tone::Warning,
                "Nothing can bring it back",
                "This project has no version control.",
            ),
            Some(_) if changes > 0 => question.note(
                Tone::Warning,
                format!("{} not committed", git::count(changes, "file")),
                "Commit first, so that Git can bring back what is lost.",
            ),
            Some(_) => question.note(
                Tone::Safe,
                "Git can bring everything back",
                "The Git panel shows what CubeMX has changed.",
            ),
        };
        let view = cx.entity();
        let answer: Answer = Box::new(move |window, cx| {
            let folder = folder.clone();
            view.update(cx, |this, cx| this.generate(folder, window, cx));
        });
        question.ask(vec![("Generate the code", answer)], window, cx);
    }

    fn generate(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.generating || !self.save_all(window, cx) {
            return;
        }
        self.generating = true;
        window.push_notification(crate::pages::going_on("CubeMX generates the code"), cx);
        let work = cx
            .background_executor()
            .spawn(async move { client::cubemx::generate(&folder, &|| false) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.generating = false;
                this.refresh(window, cx);
                let kept = result.as_ref().map_or(Vec::new(), |done| done.kept.clone());
                let note = match result {
                    Ok(done) if done.changed.is_empty() => {
                        Notification::success("CubeMX has changed nothing.")
                    }
                    Ok(done) => {
                        if this.git.read(cx).repository().is_some() {
                            this.side = Side::Git;
                        }
                        let count = git::count(done.changed.len(), "file");
                        Notification::success(format!("CubeMX has changed {count}."))
                    }
                    Err(why) => Notification::error(why).autohide(false),
                };
                window.push_notification(note, cx);
                if !kept.is_empty() {
                    let text = format!(
                        "These stayed as you changed them, and may be too old: {}",
                        kept.join(", ")
                    );
                    window.push_notification(Notification::warning(text).autohide(false), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Puts another version of ST's drivers into the project, and builds it.
    pub(crate) fn change_drivers(
        &mut self,
        action: &crate::preferences::ChangeDrivers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if self.session.read(cx).is_busy() {
            let why =
                "Wait until the build or the debug session has ended, then change the drivers.";
            return window.push_notification(Notification::error(why), cx);
        }
        if self.generating || !self.save_all(window, cx) {
            return;
        }
        self.generating = true;
        let version = action.0.clone();
        let text = format!("Getting ST's drivers {version}");
        window.push_notification(crate::pages::going_on(text), cx);
        let root = folder.clone();
        let work = cx
            .background_executor()
            .spawn(async move { client::drivers::change(&root, &version, |_, _| true) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.generating = false;
                this.refresh(window, cx);
                match result {
                    Ok(done) => {
                        let text = format!("The project has ST's drivers {} now.", done.to);
                        window.push_notification(Notification::success(text), cx);
                        if let Some(kept) = done.kept {
                            let text = format!(
                                "The old drivers are in {kept}. Bring your changes over, then \
                                 delete that folder."
                            );
                            let note = Notification::warning(text).autohide(false);
                            window.push_notification(note, cx);
                        }
                        if !done.switched_off.is_empty() {
                            let text = format!(
                                "This version has no {}. Your settings of the HAL no longer \
                                 switch that on.",
                                done.switched_off.join(", ")
                            );
                            let note = Notification::warning(text).autohide(false);
                            window.push_notification(note, cx);
                        }
                        // Another project can be open by now.
                        if this.folder.as_ref() == Some(&folder) {
                            this.build(window, cx);
                        }
                    }
                    Err(why) => {
                        window.push_notification(Notification::error(why).autohide(false), cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
