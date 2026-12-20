//! Draws the main window.

use std::path::{Path, PathBuf};

use api::{Reason, State, StepKind};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Editor,
        list::ListItem,
        menu::{PopupMenu, PopupMenuItem},
        resizable::{h_resizable, resizable_panel, v_resizable},
        tab::{Tab, TabBar},
        tree::tree,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use language::lsp_types::DiagnosticSeverity;

use crate::{
    Attach, Build, ClearBreakpoints, CloseTab, DebugMode, EditBreakpoint, EditMode, FindUses,
    FormatFile, GoBack, GoToSymbol, NewFile, OpenFolder, OpenGuide, OpenProjectSettings,
    OpenSettings, QuickOpen, RenameSymbol, Restart, RunOrHalt, RunToCursor, Save, SaveAll,
    SearchProject, ShowSerial, StepInto, StepOut, StepOver, StopAtVariable, StopDebugging,
    SwitchHeader, ToggleBreakpoint, ToggleProblems, ToggleTheme, WatchSelection, WriteProgram,
    assets, assistant,
    debug::output_view,
    files,
    led::led,
    preferences::{self, Page},
    problems,
    workbench::{Lower, Mode, Side, Workbench},
};

pub const TITLE_BAR_HEIGHT: Pixels = px(44.);

impl Workbench {
    /// Color and text for what the program does.
    fn state_text(&self, cx: &App) -> (Hsla, String) {
        let theme = cx.theme();
        let session = self.session.read(cx);
        if session.is_building() {
            return (theme.warning, "Building".into());
        }
        match session.state() {
            State::Disconnected => (theme.success, String::new()),
            State::Busy { action } => (theme.warning, action.clone()),
            State::Running => (theme.success, "Running".into()),
            State::Halted(stop) => match stop.reason {
                Reason::Breakpoint => (theme.danger, "Stopped at a breakpoint".into()),
                Reason::Watchpoint => (theme.danger, "Stopped at a data access".into()),
                Reason::Fault => (theme.danger, "Crashed".into()),
                Reason::Start => (theme.warning, "Ready to run".into()),
                Reason::Request | Reason::Step => (theme.warning, "Halted".into()),
            },
        }
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (color, state) = self.state_text(cx);
        let session = self.session.read(cx);
        let connected = session.state().is_connected();
        let lit = connected || session.is_busy();
        let project = match &self.folder {
            Some(folder) => self.project.read(cx).get().display_name(folder),
            None => "Blinkwright".into(),
        };
        let target = &self.project.read(cx).get().target;
        let chip: SharedString = if !target.chip.is_empty() {
            target.chip.clone().into()
        } else if !target.board.is_empty() {
            target.board.clone().into()
        } else {
            "Choose a chip".into()
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let steps = connected.then(|| self.debug_buttons(cx).into_any_element());
        let build = (!connected && self.folder.is_some()).then(|| {
            if self.session.read(cx).is_building() {
                return Button::new("cancel-build")
                    .small()
                    .ghost()
                    .icon(IconName::Square)
                    .tooltip_with_action("Cancel build", &crate::CancelBuild, None)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(crate::CancelBuild), cx)
                    });
            }
            Button::new("build")
                .small()
                .ghost()
                .icon(Icon::empty().path(assets::BUILD))
                .tooltip_with_action("Build", &Build, None)
                .on_click(cx.listener(|this, _, window, cx| this.build(window, cx)))
        });

        TitleBar::new().h(TITLE_BAR_HEIGHT).child(
            h_flex()
                .flex_1()
                .pr_3()
                .child(
                    h_flex()
                        .flex_1()
                        .gap_3()
                        .overflow_hidden()
                        .child(led(9., color, lit))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(project),
                        )
                        .when(self.folder.is_some(), |bar| {
                            bar.child(
                                Button::new("target")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Cpu)
                                    .label(chip)
                                    .tooltip("Chip, probe and speed")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings(Page::Chip, window, cx);
                                    })),
                            )
                        }),
                )
                .child(
                    TabBar::new("mode")
                        .segmented()
                        .small()
                        .selected_index(usize::from(self.mode == Mode::Debug))
                        .on_click(cx.listener(|this, index: &usize, _, cx| {
                            this.set_mode([Mode::Edit, Mode::Debug][*index], cx);
                        }))
                        .child(Tab::new().label("Edit"))
                        .child(Tab::new().label("Debug")),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .justify_end()
                        .gap_2()
                        .child(div().text_xs().text_color(muted).truncate().child(state))
                        .children(steps)
                        .children(build)
                        .child(self.run_button(cx)),
                ),
        )
    }

    /// Steps, restart and the end of the session.
    fn debug_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let halted = self.session.read(cx).state().is_halted();
        let button = |id: &'static str, icon: Icon, name: &'static str, action: &dyn Action| {
            Button::new(id)
                .small()
                .ghost()
                .icon(icon)
                .tooltip_with_action(name, action, None)
        };
        let own = |path: &'static str| Icon::empty().path(path);
        h_flex()
            .gap(px(2.))
            .child(
                button("step-over", own(assets::STEP_OVER), "Step over", &StepOver)
                    .disabled(!halted)
                    .on_click(cx.listener(|this, _, _, cx| this.step(StepKind::Over, cx))),
            )
            .child(
                button("step-into", own(assets::STEP_INTO), "Step into", &StepInto)
                    .disabled(!halted)
                    .on_click(cx.listener(|this, _, _, cx| this.step(StepKind::Into, cx))),
            )
            .child(
                button("step-out", own(assets::STEP_OUT), "Step out", &StepOut)
                    .disabled(!halted)
                    .on_click(cx.listener(|this, _, _, cx| this.step(StepKind::Out, cx))),
            )
            .child(
                button(
                    "restart",
                    Icon::new(IconName::RotateCw),
                    "Restart",
                    &Restart,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session.update(cx, |session, cx| session.restart(cx));
                })),
            )
            .child(
                button(
                    "stop",
                    Icon::new(IconName::Square),
                    "Stop debugging",
                    &StopDebugging,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session
                        .update(cx, |session, cx| session.disconnect(cx));
                })),
            )
    }

    fn run_button(&self, cx: &mut Context<Self>) -> Button {
        let session = self.session.read(cx);
        let running = *session.state() == State::Running;
        let (icon, label) = match session.state() {
            State::Running => (IconName::Pause, "Halt"),
            State::Halted(_) => (IconName::Play, "Run"),
            _ => (IconName::Play, "Debug"),
        };
        Button::new("run")
            .small()
            .map(|button| if running { button } else { button.primary() })
            .icon(icon)
            .label(label)
            .disabled(session.is_busy() || self.folder.is_none())
            .on_click(cx.listener(|this, _, window, cx| this.run_or_halt(window, cx)))
    }

    fn side_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.side {
            Side::Files => self.file_panel(cx).into_any_element(),
            Side::Search => self.search.clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(
                div().p_2().flex_none().child(
                    TabBar::new("side")
                        .segmented()
                        .small()
                        .w_full()
                        .selected_index(self.side as usize)
                        .on_click(cx.listener(|this, index: &usize, window, cx| {
                            if *index == 0 {
                                this.side = Side::Files;
                                cx.notify();
                            } else {
                                this.search_project(window, cx);
                            }
                        }))
                        .child(Tab::new().label("Files"))
                        .child(Tab::new().label("Search")),
                ),
            )
            .child(div().flex_1().overflow_hidden().child(content))
    }

    fn file_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let menu_view = view.clone();
        let active = self.documents.get(self.active).map(|d| d.path());
        tree(&self.files, move |index, entry, _, _, cx| {
            let item = entry.item();
            let path = PathBuf::from(item.id.as_str());
            let is_active = active.as_ref() == Some(&path);
            let is_folder = entry.is_folder();
            let icon = match (is_folder, entry.is_expanded()) {
                (true, true) => gpui_kit::assets::IconName::ChevronDown,
                (true, false) => gpui_kit::assets::IconName::ChevronRight,
                _ => crate::files::icon(&path),
            };
            let view = view.clone();
            let theme = cx.theme();
            ListItem::new(index)
                .h(px(27.))
                .py_0()
                .px_3()
                .pl(px(14. + 14. * entry.depth() as f32))
                .when(is_active, |row| row.bg(theme.sidebar_accent))
                .child(
                    h_flex()
                        .gap_2()
                        .text_size(px(13.))
                        .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
                        .child(item.label.clone()),
                )
                .on_click(move |_, window, cx| {
                    if !is_folder {
                        view.update(cx, |this, cx| {
                            this.open(path.clone(), window, cx);
                        });
                    }
                })
        })
        .context_menu(move |_, entry, menu, _, _| {
            let path = PathBuf::from(entry.item().id.as_str());
            file_menu(menu, path, entry.is_folder(), &menu_view)
        })
        .size_full()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let marks: Vec<_> = self
            .documents
            .iter()
            .enumerate()
            .map(|(index, document)| {
                self.tab_mark(index, document.modified, cx)
                    .into_any_element()
            })
            .collect();
        let theme = cx.theme();
        h_flex()
            .id("document-tabs")
            .h(px(38.))
            .flex_none()
            .overflow_x_scroll()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border)
            .children(self.documents.iter().zip(marks).enumerate().map(
                |(index, (document, mark))| {
                    let active = index == self.active;
                    h_flex()
                        .id(("tab", index))
                        .group("tab")
                        .h_full()
                        .flex_none()
                        .pl_4()
                        .pr_2()
                        .gap_2()
                        .text_size(px(13.))
                        .border_r_1()
                        .border_color(theme.border)
                        .text_color(theme.muted_foreground)
                        .when(active, |tab| {
                            tab.bg(theme.background).text_color(theme.foreground)
                        })
                        .child(Icon::new(crate::files::icon(&document.path())).xsmall())
                        .child(document.name())
                        .child(mark)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active = index;
                            cx.notify();
                        }))
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _, window, cx| {
                                this.close_tab(index, window, cx)
                            }),
                        )
                },
            ))
    }

    /// A dot for unsaved changes, which becomes the close button on hover.
    fn tab_mark(&self, index: usize, modified: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let close = Button::new(("close", index))
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_tab(index, window, cx);
            }));
        div()
            .relative()
            .size(px(20.))
            .when(modified, |mark| {
                mark.child(
                    div()
                        .absolute()
                        .inset(px(6.5))
                        .rounded_full()
                        .bg(cx.theme().warning)
                        .group_hover("tab", |dot| dot.invisible()),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .when(modified, |close| {
                        close
                            .invisible()
                            .group_hover("tab", |close| close.visible())
                    })
                    .child(close),
            )
    }

    fn editor_area(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(document) = self.documents.get(self.active) else {
            return self.welcome(cx).into_any_element();
        };
        let size = preferences::get(cx).editor.font_size;
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.tabs(cx))
            .when_some(project::preview::title(&document.path()), |panel, title| {
                panel.child(
                    h_flex()
                        .px_3()
                        .py_1()
                        .bg(cx.theme().sidebar)
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Source"),
                        )
                        .child(Button::new("preview-file").small().label(title).on_click(
                            cx.listener(|this, _, window, cx| {
                                if let Some(document) = this.documents.get(this.active) {
                                    crate::preview::show(document, window, cx);
                                }
                            }),
                        )),
                )
            })
            .child(
                div()
                    .id("editor-area")
                    .flex_1()
                    .overflow_hidden()
                    // Before the editor, which would move the cursor instead.
                    .capture_any_mouse_down(cx.listener(
                        |this, event: &MouseDownEvent, window, cx| {
                            let Some(document) = this.documents.get(this.active) else {
                                return;
                            };
                            let Some(row) = document.margin_row(event.position, cx) else {
                                return;
                            };
                            match event.button {
                                MouseButton::Left => this.toggle_breakpoint(row, cx),
                                MouseButton::Right => this.edit_breakpoint(row, window, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        },
                    ))
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if let Some(document) = this.documents.get(this.active) {
                            let row = document.margin_row(event.position, cx);
                            document.set_hovered(row, cx);
                        }
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if let (Some(document), false) = (this.documents.get(this.active), hovered)
                        {
                            document.set_hovered(None, cx);
                        }
                    }))
                    .child(
                        Editor::new(&document.editor)
                            .bordered(false)
                            .p_0()
                            .h(relative(1.))
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(size as f32)),
                    ),
            )
            .into_any_element()
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::wizard::Start;
        use gpui_kit::assets::IconName as Symbol;
        let theme = cx.theme();
        let fg = theme.muted_foreground;
        let accent = theme.primary;
        let hover = theme.sidebar_accent;
        let border = theme.border;
        let actions = [
            (
                Symbol::FileCode,
                "New project",
                "Choose a chip or board and a compatible application.",
                Some(Start::New),
            ),
            (
                Symbol::FolderOpen,
                "Open or import",
                "Open a firmware folder or a CubeMX CMake project.",
                None,
            ),
            (
                Symbol::CircuitBoard,
                "Board examples",
                "Browse examples for development boards.",
                Some(Start::Examples),
            ),
            (
                Symbol::Play,
                "Try the emulator",
                "Debug a motor controller in QEMU without hardware.",
                Some(Start::Demo),
            ),
        ];
        let actions = actions
            .into_iter()
            .enumerate()
            .map(|(i, (icon, label, hint, start))| {
                h_flex()
                    .id(("start", i))
                    .w_full()
                    .gap_3()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .cursor_pointer()
                    .hover(move |v| v.bg(hover))
                    .child(Icon::new(icon).text_color(accent))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .text_sm()
                            .child(label)
                            .child(div().text_xs().text_color(fg).child(hint)),
                    )
                    .child(Icon::new(IconName::ChevronRight).small().text_color(fg))
                    .on_click(cx.listener(move |this, _, window, cx| match start {
                        Some(start) => {
                            this.start_project(start, window, cx);
                        }
                        None => this.choose_folder(&OpenFolder, window, cx),
                    }))
            });
        let recent = self
            .history
            .folders
            .iter()
            .filter(|f| Some(*f) != self.folder.as_ref())
            .take(5)
            .cloned()
            .collect::<Vec<_>>();
        let current = self.folder.is_some();
        let headline = if current { "Workspace" } else { "Blinkwright" };
        let hint = if current {
            "Select a file in the sidebar or start another project."
        } else {
            "Build and debug embedded firmware."
        };
        v_flex()
            .size_full()
            .bg(theme.background)
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .max_h_full()
                    .id("welcome")
                    .overflow_y_scroll()
                    .w(px(530.))
                    .max_w_full()
                    .p_5()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .text_2xl()
                            .child(led(16., accent, true))
                            .child(headline),
                    )
                    .child(div().text_sm().pb_3().text_color(fg).child(hint))
                    .children(actions)
                    .when(!recent.is_empty(), |v| {
                        v.child(
                            div()
                                .pt_3()
                                .text_sm()
                                .text_color(fg)
                                .child("Recent folders"),
                        )
                    })
                    .children(recent.into_iter().enumerate().map(|(index, folder)| {
                        div()
                            .id(("recent", index))
                            .cursor_pointer()
                            .truncate()
                            .text_sm()
                            .hover(|v| v.text_color(accent))
                            .child(folder.display().to_string())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if folder.is_dir() {
                                    this.switch_folder(folder.clone(), window, cx);
                                } else {
                                    this.choose_folder(&OpenFolder, window, cx);
                                }
                            }))
                    })),
            )
    }

    /// Problems or the output of the compiler, while editing.
    fn lower_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.lower == Lower::Output {
            output_view(self.session.read(cx), cx)
        } else if self.lower == Lower::Serial {
            self.serial.clone().into_any_element()
        } else {
            let view = cx.entity();
            problems::panel(
                self.assistant.read(cx),
                self.session.read(cx).last_build(),
                move |path, start, window, cx| {
                    view.update(cx, |this, cx| {
                        this.open_at(path.to_owned(), start, 0, window, cx);
                    });
                },
                cx,
            )
            .into_any_element()
        };
        let close = Button::new("close-lower")
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .on_click(cx.listener(|this, _, _, cx| {
                this.lower = Lower::Closed;
                cx.notify();
            }));
        const PANELS: [Lower; 3] = [Lower::Problems, Lower::Output, Lower::Serial];
        let selected = PANELS.iter().position(|panel| *panel == self.lower);
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .gap_2()
            .child(
                TabBar::new("lower-tabs")
                    .underline()
                    .px_4()
                    .selected_index(selected.unwrap_or(0))
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        this.select_lower(PANELS[*index], cx);
                    }))
                    .child(Tab::new().label("Problems"))
                    .child(Tab::new().label("Build output"))
                    .child(Tab::new().label("Serial"))
                    .suffix(div().pr_3().child(close)),
            )
            .child(div().flex_1().min_h_0().child(content))
    }

    fn editor_with_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.lower == Lower::Closed {
            return self.editor_area(cx);
        }
        let lower = self.lower_panel(cx).into_any_element();
        v_resizable("edit-main")
            .child(resizable_panel().child(self.editor_area(cx)))
            .child(
                resizable_panel()
                    .size(px(200.))
                    .size_range(px(110.)..px(480.))
                    .child(lower),
            )
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.folder.is_none() {
            return self.welcome(cx).into_any_element();
        }
        match self.mode {
            Mode::Edit => h_resizable("edit-layout")
                .child(
                    resizable_panel()
                        .size(px(250.))
                        .size_range(px(180.)..px(520.))
                        .child(self.side_panel(cx)),
                )
                .child(resizable_panel().child(self.editor_with_panel(cx)))
                .into_any_element(),
            Mode::Debug => h_resizable("debug-layout")
                .child(
                    resizable_panel().child(
                        v_resizable("debug-main")
                            .child(resizable_panel().child(self.editor_area(cx)))
                            .child(
                                resizable_panel()
                                    .size(px(270.))
                                    .size_range(px(140.)..px(560.))
                                    .child(self.bottom.clone()),
                            ),
                    ),
                )
                .child(
                    resizable_panel()
                        .size(px(340.))
                        .size_range(px(280.)..px(520.))
                        .child(self.inspector.clone()),
                )
                .into_any_element(),
        }
    }

    fn problem_count(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let assistant = self.assistant.read(cx);
        let build = self.session.read(cx).last_build();
        let content = match assistant.state() {
            assistant::State::Off => return div(),
            assistant::State::Missing => h_flex().child("Code assistance needs clangd"),
            assistant::State::Failed => h_flex().child("Code assistance has stopped"),
            assistant::State::Running => {
                let kinds = [DiagnosticSeverity::ERROR, DiagnosticSeverity::WARNING];
                let all = problems::all(assistant, build);
                h_flex().gap_3().children(kinds.map(|severity| {
                    let same = all.iter().filter(|(_, p)| p.severity == Some(severity));
                    let count = same.count();
                    let color = if count == 0 {
                        cx.theme().muted_foreground
                    } else {
                        problems::color(Some(severity), cx)
                    };
                    h_flex()
                        .gap_1()
                        .child(
                            Icon::new(problems::icon(Some(severity)))
                                .xsmall()
                                .text_color(color),
                        )
                        .child(count.to_string())
                }))
            }
        };
        let missing = assistant.state() == assistant::State::Missing;
        div().child(
            content
                .id("problem-count")
                .h(px(22.))
                .px_2()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|item| item.bg(cx.theme().sidebar_accent))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if missing {
                        this.open_settings(Page::Tools, window, cx);
                    } else {
                        this.toggle_problems(cx);
                    }
                })),
        )
    }

    fn toggle_problems(&mut self, cx: &mut Context<Self>) {
        self.lower = if self.lower == Lower::Problems && self.mode == Mode::Edit {
            Lower::Closed
        } else {
            Lower::Problems
        };
        self.set_mode(Mode::Edit, cx);
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let problems = self.problem_count(cx).into_any_element();
        let theme = cx.theme();
        let language = self
            .documents
            .get(self.active)
            .map(|d| files::language_name(&d.path()));
        h_flex()
            .h(px(28.))
            .flex_none()
            .px_2()
            .gap_4()
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(problems)
            .children(self.session.read(cx).last_build().map(|report| {
                let result = if report.cancelled {
                    "Build cancelled"
                } else if report.success {
                    "Built"
                } else {
                    "Build failed"
                };
                format!("{result} in {:.1} s", report.seconds)
            }))
            .child(div().flex_1())
            .children(
                self.cursor(cx)
                    .map(|p| format!("Line {}, column {}", p.line + 1, p.character + 1)),
            )
            .children(language)
            .child(
                Button::new("settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings)
                    .tooltip("Settings")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
            )
    }
}

fn file_menu(
    menu: PopupMenu,
    path: PathBuf,
    is_folder: bool,
    view: &Entity<Workbench>,
) -> PopupMenu {
    let folder = if is_folder {
        path.clone()
    } else {
        path.parent().unwrap_or(Path::new("")).to_owned()
    };
    type Command = fn(&mut Workbench, PathBuf, &mut Window, &mut Context<Workbench>);
    let item = |label: &'static str, target: &PathBuf, run: Command| {
        let (view, target) = (view.clone(), target.clone());
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let (view, target) = (view.clone(), target.clone());
            // After the menu has given the focus back.
            window.defer(cx, move |window, cx| {
                view.update(cx, |this, cx| run(this, target, window, cx));
            });
        })
    };
    let reveal = if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in file manager"
    };
    let menu = if is_folder {
        menu
    } else {
        let menu = menu.item(item(
            "View bytes on disk…",
            &path,
            |_, path, window, cx| crate::byte_view::open(path, window, cx),
        ));
        if crate::files::external_project(&path) {
            menu.item(item(
                "Open in associated application…",
                &path,
                Workbench::open_external,
            ))
        } else {
            menu
        }
    };
    menu.item(item("New file…", &folder, Workbench::new_file))
        .item(item("New folder…", &folder, Workbench::new_folder))
        .item(PopupMenuItem::separator())
        .item(item("Rename…", &path, Workbench::rename))
        .item(item("Move to trash…", &path, Workbench::delete))
        .item(PopupMenuItem::separator())
        .item(item(reveal, &path, |_, path, _, cx| cx.reveal_path(&path)))
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Frames are requested only while live data is visible, so an idle
        // window uses no processor time.
        let moves = self.mode == Mode::Debug && self.bottom.read(cx).is_moving();
        if moves && *self.session.read(cx).state() == State::Running {
            let bottom = self.bottom.clone();
            window.on_next_frame(move |_, cx| bottom.update(cx, |_, cx| cx.notify()));
            let view = cx.entity();
            window.on_next_frame(move |_, cx| view.update(cx, |_, cx| cx.notify()));
        }
        v_flex()
            .key_context("Workbench")
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::reveal_recovery))
            .on_action(cx.listener(Self::new_project))
            .on_action(cx.listener(Self::choose_folder))
            .on_action(cx.listener(|this, _: &NewFile, window, cx| {
                if let Some(folder) = this.folder.clone() {
                    this.new_file(folder, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAll, window, cx| {
                this.save_all(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_tab(this.active, window, cx);
            }))
            .on_action(cx.listener(|this, _: &QuickOpen, window, cx| this.open_palette(window, cx)))
            .on_action(cx.listener(|this, _: &SearchProject, window, cx| {
                this.search_project(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FormatFile, window, cx| {
                this.format(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchHeader, window, cx| {
                this.switch_header(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToSymbol, window, cx| {
                this.go_to_symbol(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindUses, window, cx| this.find_uses(window, cx)))
            .on_action(cx.listener(|this, _: &RenameSymbol, window, cx| {
                this.rename_symbol(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_back(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleProblems, _, cx| this.toggle_problems(cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(Page::Appearance, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenProjectSettings, window, cx| {
                this.open_settings(Page::Chip, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenGuide, window, cx| this.open_guide(window, cx)))
            .on_action(cx.listener(|this, _: &EditMode, _, cx| this.set_mode(Mode::Edit, cx)))
            .on_action(cx.listener(|this, _: &DebugMode, _, cx| this.set_mode(Mode::Debug, cx)))
            .on_action(cx.listener(|this, _: &crate::CancelBuild, _, cx| {
                this.session
                    .update(cx, |session, cx| session.cancel_build(cx));
            }))
            .on_action(cx.listener(|this, _: &Build, window, cx| this.build(window, cx)))
            .on_action(cx.listener(|this, _: &WriteProgram, window, cx| {
                this.write_program(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowSerial, _, cx| this.show_serial(cx)))
            .on_action(cx.listener(|this, _: &Attach, window, cx| this.attach(window, cx)))
            .on_action(cx.listener(|this, _: &RunOrHalt, window, cx| {
                this.run_or_halt(window, cx);
            }))
            .on_action(cx.listener(|this, _: &StepOver, _, cx| this.step(StepKind::Over, cx)))
            .on_action(cx.listener(|this, _: &StepInto, _, cx| this.step(StepKind::Into, cx)))
            .on_action(cx.listener(|this, _: &StepOut, _, cx| this.step(StepKind::Out, cx)))
            .on_action(cx.listener(|this, _: &RunToCursor, _, cx| this.run_to_cursor(cx)))
            .on_action(cx.listener(|this, _: &WatchSelection, _, cx| this.watch_selection(cx)))
            .on_action(cx.listener(|this, _: &Restart, _, cx| {
                this.session.update(cx, |session, cx| session.restart(cx));
            }))
            .on_action(cx.listener(|this, _: &StopDebugging, _, cx| {
                this.session
                    .update(cx, |session, cx| session.disconnect(cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleBreakpoint, _, cx| {
                if let Some(position) = this.cursor(cx) {
                    this.toggle_breakpoint(position.line as usize, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &EditBreakpoint, window, cx| {
                if let Some(position) = this.cursor(cx) {
                    this.edit_breakpoint(position.line as usize, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &StopAtVariable, window, cx| {
                this.stop_at_variable(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearBreakpoints, _, cx| {
                this.breakpoints.update(cx, |breakpoints, cx| {
                    breakpoints.clear();
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|_, _: &ToggleTheme, window, cx| {
                let dark = cx.theme().is_dark();
                preferences::change(window, cx, |settings| {
                    settings.theme = if dark {
                        settings::Theme::Light
                    } else {
                        settings::Theme::Dark
                    };
                });
            }))
            .child(self.title_bar(cx))
            .child(div().flex_1().overflow_hidden().child(self.body(cx)))
            .child(self.status_bar(cx))
    }
}
