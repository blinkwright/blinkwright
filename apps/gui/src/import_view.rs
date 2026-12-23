//! Shows what the import of another tool's project writes, before it does.

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::import::{self, Candidate, Plan};

use crate::{
    preferences::controls::{choice, heading, muted, option},
    project_file::ProjectFile,
    question::{Tone, notice},
};

/// More do not fit beside each other.
const MOST_TABS: usize = 4;

pub(crate) struct ImportView {
    project: Entity<ProjectFile>,
    candidates: Vec<Candidate>,
    chosen: usize,
    /// For Keil and IAR: their compiler goes on building.
    debug_only: bool,
    /// For a project that does not name its chip exactly.
    chip: Entity<InputState>,
    plan: Result<Plan, String>,
}

/// Whether an import would add something to this folder.
pub(crate) fn offers(candidates: &[Candidate], project: &ProjectFile) -> bool {
    let Some(folder) = project.folder() else {
        return false;
    };
    let cmake = folder.join("CMakeLists.txt").exists();
    let builds = |one: &Candidate| one.builds() && !cmake;
    !candidates.is_empty() && (!project.exists() || candidates.iter().any(builds))
}

/// `STM32CubeIDE`, or `Keil µVision and IAR Embedded Workbench`.
pub(crate) fn tools(candidates: &[Candidate]) -> String {
    let mut names: Vec<_> = candidates.iter().map(|one| one.tool.name()).collect();
    names.dedup();
    names.join(" and ")
}

pub(crate) fn open(
    project: Entity<ProjectFile>,
    candidates: Vec<Candidate>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ImportView> {
    let chip = cx.new(|cx| InputState::new(window, cx).placeholder("For example STM32F401RE"));
    let view = cx.new(|cx| {
        cx.subscribe(&chip, |this: &mut ImportView, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.make_plan(cx);
            }
        })
        .detach();
        let mut view = ImportView {
            project,
            candidates,
            chosen: 0,
            debug_only: false,
            chip,
            plan: Err(String::new()),
        };
        view.make_plan(cx);
        view
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(640.))
            .centered()
            .p_0()
            .close_button(false)
            .child(content.clone())
    });
    view
}

impl ImportView {
    /// The chosen one, with or without a change of the compiler.
    fn candidate(&self) -> Candidate {
        let candidate = self.candidates[self.chosen].clone();
        match self.debug_only {
            true => candidate.debug_only(),
            false => candidate,
        }
    }

    pub(crate) fn only_debug(&mut self, only: bool, cx: &mut Context<Self>) {
        self.debug_only = only;
        self.make_plan(cx);
    }

    /// Who builds a project of Keil or IAR from now on.
    fn compiler(&self, cx: &mut Context<Self>) -> Option<Div> {
        let candidate = &self.candidates[self.chosen];
        if !candidate.changes_compiler() {
            return None;
        }
        let tool = candidate.tool.name();
        let about = match self.debug_only {
            true => format!("{tool} builds the program, and you debug it here."),
            false => format!("Free, and without {tool}. Your source files stay as they are."),
        };
        let names = [
            "Build here with GCC".to_owned(),
            "Only debug here".to_owned(),
        ];
        let view = cx.entity();
        let tabs = choice(
            "import-compiler",
            names,
            usize::from(self.debug_only),
            move |index, _, cx| view.update(cx, |this, cx| this.only_debug(index == 1, cx)),
        );
        Some(
            v_flex()
                .gap_1()
                .child(h_flex().child(tabs))
                .child(muted(about, cx)),
        )
    }

    fn make_plan(&mut self, cx: &mut Context<Self>) {
        let candidate = self.candidate();
        let typed = self.chip.read(cx).value().trim().to_owned();
        let typed = candidate.chip.is_none().then_some(typed.as_str());
        self.plan = match self.project.read(cx).folder() {
            Some(folder) => import::plan(folder, &candidate, typed),
            None => Err("Open a folder first.".into()),
        };
        cx.notify();
    }

    pub(crate) fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        self.chosen = index;
        self.make_plan(cx);
    }

    /// Whether it worked. The dialog stays open with the reason if not.
    pub(crate) fn import(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(folder) = self.project.read(cx).folder().map(ToOwned::to_owned) else {
            return false;
        };
        let Ok(plan) = &self.plan else {
            return false;
        };
        if let Err(problem) = import::apply(&folder, plan) {
            self.plan = Err(problem);
            cx.notify();
            return false;
        }
        self.project.update(cx, ProjectFile::reload);
        true
    }

    fn configurations(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.candidates.len() < 2 {
            return None;
        }
        let first = &self.candidates[0].file;
        let one_file = self.candidates.iter().all(|one| one.file == *first);
        let names = self.candidates.iter().map(|one| match one_file {
            true => one.configuration.clone(),
            false => format!("{} · {}", one.configuration, one.file),
        });
        let view = cx.entity();
        let set = move |index: usize, cx: &mut App| {
            view.update(cx, |this, cx| this.choose(index, cx));
        };
        if one_file && self.candidates.len() <= MOST_TABS {
            let tabs = choice("configurations", names, self.chosen, move |index, _, cx| {
                set(index, cx);
            });
            return Some(h_flex().child(tabs).into_any_element());
        }
        let list = names.enumerate().map(|(index, name)| {
            let (set, chosen) = (set.clone(), index == self.chosen);
            option(
                ("configuration", index),
                name,
                None,
                chosen,
                move |_, cx| set(index, cx),
                cx,
            )
        });
        Some(
            v_flex()
                .id("configurations")
                .max_h(px(140.))
                .overflow_y_scroll()
                .children(list)
                .into_any_element(),
        )
    }

    fn facts(&self, cx: &App) -> Div {
        let one = &self.candidates[self.chosen];
        let count = |count: usize, one: &str, many: &str| match count {
            1 => format!("1 {one}"),
            count => format!("{count} {many}"),
        };
        let contents = [
            count(one.sources.len(), "source file", "source files"),
            count(one.includes.len(), "include folder", "include folders"),
            count(one.defines.len(), "definition", "definitions"),
        ];
        let line = |name: &'static str, value: AnyElement| {
            h_flex()
                .min_h(px(28.))
                .text_sm()
                .child(muted(name, cx).w(px(110.)).flex_none())
                .child(value)
        };
        let chip = match &one.chip {
            Some(chip) => div().child(chip.clone()).into_any_element(),
            None => Input::new(&self.chip).w(px(240.)).into_any_element(),
        };
        v_flex()
            .child(line("Project", one.file.clone().into_any_element()))
            .child(line("Chip", chip))
            .child(line("Contents", contents.join(", ").into_any_element()))
    }

    /// What is written, or why nothing can be.
    fn result(&self, cx: &App) -> Div {
        let one = &self.candidate();
        let entry = |text: String| div().flex_none().text_sm().child(text);
        let notes = match &self.plan {
            Ok(plan) => &plan.notes,
            Err(_) => &one.notes,
        };
        // What needs care comes before a list that nobody has to read.
        v_flex()
            .when(!notes.is_empty(), |view| {
                view.child(heading("Please check", cx)).child(
                    v_flex().gap_2().children(
                        notes
                            .iter()
                            .map(|note| notice(Tone::Warning, note.clone(), cx)),
                    ),
                )
            })
            .map(|view| match &self.plan {
                Ok(plan) => {
                    let files = plan.files.iter().map(|(name, _)| entry(name.clone()));
                    let settings = plan.settings.join(", ");
                    view.child(heading("New or changed in this folder", cx))
                        .children(files)
                        .when(!settings.is_empty(), |view| {
                            view.child(entry(format!("{} ({settings})", project::FILE_NAME)))
                        })
                }
                Err(problem) => view.child(div().pt_3().child(notice(
                    Tone::Warning,
                    problem.clone(),
                    cx,
                ))),
            })
    }
}

impl Render for ImportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = format!("Import from {}", self.candidates[self.chosen].tool.name());
        v_flex()
            .p_5()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_lg().font_weight(FontWeight::MEDIUM).child(title))
                    .child(muted("The project of the other tool stays as it is.", cx)),
            )
            .children(self.configurations(cx))
            .children(self.compiler(cx))
            .child(self.facts(cx))
            .child(
                div()
                    .id("import-result")
                    .max_h(px(250.))
                    .overflow_y_scroll()
                    .child(self.result(cx)),
            )
            .child(
                h_flex()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_3()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("import-cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("import-apply")
                            .primary()
                            .label("Import")
                            .disabled(self.plan.is_err())
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.import(cx) {
                                    window.close_dialog(cx);
                                    let done = Notification::success("The project is imported.");
                                    window.push_notification(done, cx);
                                }
                            })),
                    ),
            )
    }
}
