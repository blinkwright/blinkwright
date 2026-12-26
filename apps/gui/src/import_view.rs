//! Shows what the import of another tool's project writes, before it does.

use gpui_kit::{
    component::{
        Disableable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    *,
};
use project::import::{self, Candidate, Plan};

use crate::{
    pages::{self, Page, facts, shows_details},
    preferences::controls::{choice, muted, option, row},
    project_file::ProjectFile,
    question::{Tone, note},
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
    is_done: bool,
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
            is_done: false,
        };
        view.make_plan(cx);
        view
    });
    let content = view.clone();
    crate::pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(crate::pages::WIDTH)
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
        self.is_done = true;
        cx.notify();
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

    /// Only a missing chip needs the user.
    fn chip(&self, cx: &App) -> Div {
        let control = match &self.candidates[self.chosen].chip {
            Some(chip) => div().text_sm().child(chip.clone()).into_any_element(),
            None => Input::new(&self.chip).w(px(240.)).into_any_element(),
        };
        let is_known = self.candidates[self.chosen].chip.is_some();
        let hint = (!is_known).then_some("It is printed on the chip, or on the box of the board.");
        row("Chip", hint, control, cx)
    }

    /// Whether it can go on, in one sentence.
    fn status(&self, page: Page, cx: &App) -> Page {
        let tool = self.candidates[self.chosen].tool.name();
        match &self.plan {
            Err(problem) => page.status(
                Tone::Warning,
                "Something is missing for the import",
                problem.clone(),
                cx,
            ),
            Ok(plan) if plan.notes.is_empty() => {
                let detail = format!("Your project of {tool} stays as it is.");
                page.status(Tone::Good, "Ready to import", detail, cx)
            }
            Ok(_) => {
                let detail = format!("Your project of {tool} stays as it is.");
                page.status(Tone::Good, "Ready to import", detail, cx)
            }
        }
    }

    /// What to look at later is one note, so that it does not look like many
    /// problems.
    fn notes(&self, cx: &App) -> Option<Div> {
        let candidate = self.candidate();
        let notes = match &self.plan {
            Ok(plan) => &plan.notes,
            Err(_) => &candidate.notes,
        };
        let headline = match notes.len() {
            0 => return None,
            1 => "Look at this after the import".to_owned(),
            count => format!("Look at these {count} things after the import"),
        };
        let lines: Vec<_> = notes.iter().map(|text| format!("•  {text}")).collect();
        Some(note(Tone::Info, headline, lines.join("\n"), cx).flex_none())
    }

    /// What is read, and what is written.
    fn details(&self, cx: &App) -> Div {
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
        let written = self.plan.as_ref().map(|plan| {
            let files = plan.files.iter().map(|(name, _)| name.clone());
            let settings = plan.settings.join(", ");
            let settings =
                (!settings.is_empty()).then(|| format!("{} ({settings})", project::FILE_NAME));
            files.chain(settings).collect::<Vec<_>>().join("\n")
        });
        let contents = contents.join(", ");
        facts(
            [
                ("Project", one.file.as_str()),
                ("Contents", &contents),
                ("Writes", written.as_deref().unwrap_or_default()),
            ],
            cx,
        )
    }

    /// The import is done. What comes next?
    fn done(&self, cx: &App) -> Div {
        let candidate = self.candidate();
        let page = Page::new("Import");
        let tool = candidate.tool.name();
        match candidate.builds() {
            true => page
                .status(
                    Tone::Good,
                    "The project is imported",
                    "Build it now to see whether everything is there.",
                    cx,
                )
                .button(pages::build_button()),
            false => page.status(
                Tone::Good,
                "The project is imported",
                format!("Build it with {tool}, then debug it here."),
                cx,
            ),
        }
        .show(cx)
    }
}

impl Render for ImportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_done {
            return self.done(cx);
        }
        let title = format!("Import from {}", self.candidates[self.chosen].tool.name());
        let import = Button::new("import-apply")
            .primary()
            .label("Import")
            .disabled(self.plan.is_err())
            .on_click(cx.listener(|this, _, _, cx| {
                this.import(cx);
            }));
        let choices = [self.configurations(cx)]
            .into_iter()
            .flatten()
            .chain(self.compiler(cx).map(IntoElement::into_any_element));
        let has_details = shows_details(cx);
        self.status(Page::new(title), cx)
            .body(choices)
            .body([self.chip(cx)])
            .body(self.notes(cx))
            .body(has_details.then(|| self.details(cx)))
            .details(cx)
            .cancels()
            .button(import)
            .show(cx)
    }
}
