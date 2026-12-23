//! The guide for the first start and for new projects. It shows the same
//! pages as the settings, one after the other.

use std::rc::Rc;

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::History;

use super::{
    Page,
    controls::{muted, option, title, two_columns},
    project_form::ProjectForm,
    tools_view::{self, ToolsView},
};
use crate::{debug::Session, led::led, project_file::ProjectFile};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Tools,
    Folder,
    Chip,
    Probe,
    Build,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Tools => "Tools",
            Self::Folder => "Project",
            Self::Chip => "Chip",
            Self::Probe => "Debug probe",
            Self::Build => "Build and start",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Tools => "Most of it is found by itself. You can add the rest later.",
            Self::Folder => "Choose the folder that contains your firmware.",
            Self::Chip => Page::Target.description(),
            Self::Probe => Page::Probe.description(),
            Self::Build => "Leave the fields empty if the automatic choice is right.",
        }
    }
}

type Callback = Rc<dyn Fn(&mut Window, &mut App)>;
type FolderCallback = Rc<dyn Fn(std::path::PathBuf, &mut Window, &mut App)>;

/// What the guide asks the window to do.
#[derive(Clone)]
pub struct Callbacks {
    pub choose_folder: Callback,
    pub open_folder: FolderCallback,
    pub debug: Callback,
    /// The user does not want it for this project.
    pub skipped: Rc<dyn Fn(&mut App)>,
}

struct Guide {
    steps: Vec<Step>,
    current: usize,
    session: Entity<Session>,
    project: Entity<ProjectFile>,
    form: Option<Entity<ProjectForm>>,
    tools: Entity<ToolsView>,
    recent: Vec<std::path::PathBuf>,
    callbacks: Callbacks,
}

pub fn open(
    session: &Entity<Session>,
    history: &History,
    callbacks: Callbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let project = session.read(cx).project().clone();
    let tools = tools_view::view(cx);
    let has_folder = project.read(cx).folder().is_some();
    let compiler = super::get(cx).tools.compiler.clone();
    let misses = project.read(cx).folder().is_some_and(|folder| {
        let needs = client::needs::inspect(folder, compiler.as_deref());
        needs.missing().next().is_some()
    });
    let mut steps = vec![Step::Chip, Step::Probe, Step::Build];
    if !has_folder {
        steps.insert(0, Step::Folder);
    }
    if !has_folder || misses {
        steps.insert(0, Step::Tools);
    }
    let recent = history.folders.clone();
    let (session, skipped) = (session.clone(), callbacks.skipped.clone());
    let view = cx.new(|cx| {
        cx.observe_in(&project, window, Guide::project_changed)
            .detach();
        let mut guide = Guide {
            steps,
            current: 0,
            session,
            project,
            form: None,
            tools,
            recent,
            callbacks,
        };
        guide.make_form(window, cx);
        guide
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (view, skipped) = (view.clone(), skipped.clone());
        dialog
            .w(px(820.))
            .p_0()
            .overlay_closable(false)
            .child(view.clone())
            .on_cancel(move |_, _, cx| {
                if view.read(cx).project.read(cx).folder().is_some() {
                    skipped(cx);
                }
                true
            })
    });
}

impl Guide {
    fn step(&self) -> Step {
        self.steps[self.current]
    }

    fn has_folder(&self, cx: &App) -> bool {
        self.project.read(cx).folder().is_some()
    }

    fn make_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_folder(cx) {
            let session = self.session.clone();
            self.form = Some(cx.new(|cx| ProjectForm::new(session, window, cx)));
            self.accept_suggestion(cx);
        }
    }

    /// The chip that the project itself names is nearly always right.
    fn accept_suggestion(&mut self, cx: &mut Context<Self>) {
        let project = self.project.read(cx);
        let chosen = project.get().has_target();
        // Some frameworks build for a board, which only the user knows.
        let folder = project.folder();
        let folder = folder.filter(|folder| !project::system(folder).has_boards());
        // Importing vendor files needs a visible choice in the chip step.
        let folder = folder.filter(|folder| matches!(project::cubemx::inspect(folder), Ok(None)));
        let folder = folder
            // A makefile can also be used as it is.
            .filter(|folder| {
                let found = project::import::inspect(folder);
                found.is_ok_and(|found| {
                    found
                        .iter()
                        .all(|one| one.tool == project::import::Tool::Make)
                })
            });
        let chip = folder.and_then(project::suggest_chip);
        let project = self.project.clone();
        if let (false, Some(chip)) = (chosen, chip) {
            // The project file can be busy telling about its new folder.
            cx.defer(move |cx| {
                project.update(cx, |file, cx| {
                    file.change(|project| project.target.chip = chip, cx);
                });
            });
        }
    }

    fn project_changed(
        &mut self,
        _: Entity<ProjectFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.step() == Step::Folder && self.has_folder(cx) {
            self.make_form(window, cx);
            self.current += 1;
        }
        cx.notify();
    }

    fn can_go(&self, cx: &App) -> bool {
        match self.step() {
            Step::Folder => self.has_folder(cx),
            Step::Chip => self.project.read(cx).get().has_target(),
            _ => true,
        }
    }

    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (success, primary) = (theme.success, theme.primary);
        let (muted, foreground) = (theme.muted_foreground, theme.foreground);
        let current = self.current;
        let steps = self.steps.clone();
        v_flex()
            .gap(px(2.))
            .child(
                h_flex()
                    .px_2()
                    .pt_1()
                    .pb_4()
                    .gap_3()
                    .child(led(10., success, true))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Blinkwright"),
                    ),
            )
            .children(steps.into_iter().enumerate().map(|(index, step)| {
                let done = index < current;
                h_flex()
                    .id(step.name())
                    .h(px(32.))
                    .px_2()
                    .gap_3()
                    .text_sm()
                    .text_color(if index == current { foreground } else { muted })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(20.))
                            .rounded_full()
                            .text_xs()
                            .when(index == current, |mark| {
                                mark.bg(primary.opacity(0.2)).text_color(primary)
                            })
                            .map(|mark| {
                                if done {
                                    mark.child(
                                        Icon::new(IconName::Check).xsmall().text_color(success),
                                    )
                                } else {
                                    mark.child((index + 1).to_string())
                                }
                            }),
                    )
                    .child(step.name())
                    .when(done, |item| {
                        item.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.current = index;
                                cx.notify();
                            }))
                    })
            }))
    }

    fn folder(&self, cx: &App) -> AnyElement {
        let choose = self.callbacks.choose_folder.clone();
        let chosen = self.project.read(cx).folder();
        let recent = self.recent.iter().take(6).enumerate().map(|(index, path)| {
            let (open, folder) = (self.callbacks.open_folder.clone(), path.clone());
            option(
                ("recent", index),
                crate::palette::file_name(path),
                Some(path.display().to_string().into()),
                chosen == Some(path),
                move |window, cx| open(folder.clone(), window, cx),
                cx,
            )
        });
        v_flex()
            .gap_3()
            .child(
                h_flex().child(
                    Button::new("choose-folder")
                        .primary()
                        .icon(IconName::FolderOpen)
                        .label("Choose a folder")
                        .on_click(move |_, window, cx| choose(window, cx)),
                ),
            )
            .child(muted(
                "Projects for CMake, Make, STM32CubeIDE, Zephyr and ESP-IDF work as they are. Nothing in them is \
                 changed, except for one new file with your choices, blinkwright.toml.",
                cx,
            ))
            .children(recent)
            .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let last = self.current + 1 == self.steps.len();
        let first = self.current == 0;
        let can_go = self.can_go(cx);
        let (debug, skipped) = (self.callbacks.debug.clone(), self.callbacks.skipped.clone());
        let has_folder = self.has_folder(cx);
        h_flex()
            .px_5()
            .py_3()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .when(!last, |bar| {
                bar.child(
                    Button::new("later")
                        .ghost()
                        .small()
                        .label("Not now")
                        .on_click(move |_, window, cx| {
                            if has_folder {
                                skipped(cx);
                            }
                            window.close_dialog(cx);
                        }),
                )
            })
            .child(div().flex_1())
            .when(!first, |bar| {
                bar.child(
                    Button::new("back")
                        .small()
                        .label("Back")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.current -= 1;
                            cx.notify();
                        })),
                )
            })
            .map(|bar| {
                if last {
                    bar.child(
                        Button::new("done")
                            .small()
                            .label("Done")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("debug")
                            .primary()
                            .small()
                            .icon(IconName::Play)
                            .label("Debug")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                debug(window, cx);
                            }),
                    )
                } else {
                    bar.child({
                        use gpui_kit::component::Disableable as _;
                        Button::new("next")
                            .primary()
                            .small()
                            .label("Next")
                            .disabled(!can_go)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.current += 1;
                                cx.notify();
                            }))
                    })
                }
            })
    }
}

impl Render for Guide {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = self.step();
        let content = match (step, self.form.clone()) {
            (Step::Chip, Some(form)) => form.update(cx, |form, cx| form.target(cx)),
            (Step::Probe, Some(form)) => form.update(cx, |form, cx| form.probe(cx)),
            (Step::Build, Some(form)) => form.update(cx, |form, cx| form.build(cx)),
            // With a project, only what this one needs.
            (Step::Tools, Some(form)) => form.update(cx, |form, cx| form.needs(cx)),
            (Step::Tools, None) => self.tools.clone().into_any_element(),
            _ => self.folder(cx),
        };
        let page = v_flex()
            .size_full()
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_5()
                    .child(title(step.name(), step.description(), cx))
                    .child(
                        div()
                            .id(step.name())
                            .flex_1()
                            .min_h_0()
                            .when(step != Step::Chip, |page| page.overflow_y_scroll())
                            .child(content),
                    ),
            )
            .child(self.footer(cx));
        let nav = self.nav(cx).into_any_element();
        two_columns(nav, page, cx)
    }
}
