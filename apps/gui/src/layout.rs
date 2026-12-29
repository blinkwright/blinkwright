//! Draws the main window.

use std::path::{Path, PathBuf};

use api::{Reason, State, StepKind};
use gpui_kit::{
    assets::IconName as Symbol,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Editor, EditorState, ToggleCodeActions, default_context_menu},
        list::ListItem,
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
        native_menu::NativeMenu,
        resizable::{h_resizable, resizable_panel, v_resizable},
        tab::{Tab, TabBar},
        tree::tree,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use language::lsp_types::DiagnosticSeverity;

use client::analysis::Rules;

use crate::{
    Attach, Build, CheckForUpdates, ClearBreakpoints, CloneRepository, CloseTab, DebugMode,
    EditBreakpoint, EditMode, FileChanges, FileHistory, FindCallers, FindUses, FormatFile,
    GitFetch, GitPull, GitPush, GoBack, GoForward, GoToFunction, GoToSymbol, NewBranch, NewFile,
    OpenGuide, OpenProjectSettings, OpenSettings, OpenState, QuickOpen, RenameSymbol, Restart,
    RunOrHalt, RunToCursor, Save, SaveAll, SaveState, SearchProject, ShowGit, ShowHistory,
    ShowSerial, SplitEditor, StashChanges, StepInto, StepOut, StepOver, StopAtVariable,
    StopDebugging, SwitchHeader, ToggleBreakpoint, ToggleProblems, ToggleTerminal, ToggleTheme,
    WatchSelection, WhoWrote, WriteProgram, assets, assistant,
    debug::output_view,
    files,
    git::{Action as GitAction, Subject, branch_menu, color, entry, icon as git_icon, letter},
    led::led,
    line_edits::LineCommand,
    preferences::{self, Page},
    problems,
    start::{ClearRecent, OpenRecent, drop_area},
    updating,
    workbench::{Lower, Mode, Sheet, Side, Workbench},
};

pub const TITLE_BAR_HEIGHT: Pixels = px(44.);
/// From here on there is room for all menus beside the project.
pub(crate) const ALL_MENUS: Pixels = px(1620.);
const END_OF_TITLE_BAR: Pixels = px(12.);
/// Of the folders in the file tree.
const ARROW: Pixels = px(12.);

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
            State::Busy { action, .. } => (theme.warning, action.clone()),
            State::Running => (theme.success, "Running".into()),
            State::Halted(stop) => {
                let (color, text) = match stop.reason {
                    Reason::Breakpoint => (theme.danger, "Stopped at a breakpoint".into()),
                    Reason::Watchpoint => (theme.danger, "Stopped at a data access".into()),
                    Reason::Fault => (theme.danger, "Crashed".into()),
                    Reason::Start => (theme.warning, "Ready to run".into()),
                    Reason::Request | Reason::Step => (
                        theme.warning,
                        session
                            .stopped_by()
                            .map_or_else(|| "Halted".into(), |name| format!("Halted by {name}")),
                    ),
                };
                // The others stand still too, but only one has a reason.
                let by_itself = matches!(
                    stop.reason,
                    Reason::Breakpoint | Reason::Watchpoint | Reason::Fault
                );
                match stop.core.filter(|_| by_itself && session.cores().is_some()) {
                    Some(core) => (color, format!("{text} on core {core}")),
                    None => (color, text),
                }
            }
        }
    }

    /// The window draws its own title bar, but the system lists it by this name.
    fn update_window_title(&mut self, window: &mut Window, cx: &App) {
        let title = match &self.folder {
            Some(folder) => {
                let name = self.project.read(cx).get().display_name(folder);
                format!("{name} – Blinkwright")
            }
            None => "Blinkwright".into(),
        };
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (color, state) = self.state_text(cx);
        let session = self.session.read(cx);
        let connected = session.state().is_connected();
        let lit = connected || session.is_busy();
        let project = self
            .folder
            .as_ref()
            .map(|folder| self.project.read(cx).get().display_name(folder));
        let file = self.project.read(cx).get().clone().with_profile();
        let profile = file.profile().map(|profile| profile.name.clone());
        let has_profiles = !file.profiles.is_empty();
        let target = &file.target;
        let chip: SharedString = if !target.chip.is_empty() {
            target.chip.clone().into()
        } else if !target.board.is_empty() {
            target.board.clone().into()
        } else {
            "Choose a chip".into()
        };
        let chip = match profile {
            Some(profile) => format!("{chip} · {profile}").into(),
            None => chip,
        };
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        // In the middle of the line they look too high beside the letters.
        let braces = Icon::empty()
            .path(assets::BRACES)
            .text_color(theme.primary)
            .relative()
            .top(px(2.));
        let steps = connected.then(|| self.debug_buttons(cx).into_any_element());
        let build = (!connected && self.folder.is_some()).then(|| {
            if self.session.read(cx).is_building() {
                return Button::new("cancel-build")
                    .small()
                    .ghost()
                    .icon(IconName::Square)
                    .label("Cancel build")
                    .tooltip_with_action("Stop building", &crate::CancelBuild, None)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(crate::CancelBuild), cx)
                    });
            }
            Button::new("build")
                .small()
                .ghost()
                .icon(Icon::empty().path(assets::BUILD))
                .label("Build")
                .tooltip_with_action("Compile the project, without a chip", &Build, None)
                .on_click(cx.listener(|this, _, window, cx| this.build(window, cx)))
        });

        let (before, after) = beside_title_bar(window);
        // Without a project nothing stands in the middle.
        let all_menus = self.folder.is_none() || window.viewport_size().width >= ALL_MENUS;

        let bar = TitleBar::new()
            .h(TITLE_BAR_HEIGHT)
            // The library keeps the place of the buttons also in full screen.
            .pl(before)
            // On Linux the library draws this button, and it would close the
            // window without the question about what is not saved.
            .on_close_window(cx.listener(|this, _, window, cx| this.close_window(window, cx)));
        bar.child(
            h_flex()
                .flex_1()
                .min_w_0()
                .pr(END_OF_TITLE_BAR)
                .child(
                    h_flex()
                        .flex_1()
                        // Both sides end at the same distance from the middle
                        // of the window.
                        .flex_basis((after - before).max(px(0.)))
                        .gap_3()
                        .overflow_hidden()
                        .map(|left| match self.menu_bar.clone() {
                            Some(bar) if all_menus => left.child(
                                h_flex()
                                    .flex_none()
                                    .gap_1()
                                    .child(braces.small())
                                    .child(bar),
                            ),
                            Some(_) => left.child(menu_button(braces)),
                            // The system shows the menus, but not the name.
                            None => left.child(
                                h_flex()
                                    .flex_none()
                                    .gap_1p5()
                                    .debug_selector(|| "name".into())
                                    .child(braces.small())
                                    .child(div().text_sm().child("Blinkwright")),
                            ),
                        })
                        .when_some(project, |left, project| {
                            left.child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(project),
                            )
                        })
                        .when(self.folder.is_some(), |bar| {
                            let button = Button::new("target")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Cpu)
                                .label(chip);
                            if has_profiles {
                                let view = cx.entity();
                                return bar.child(in_title_bar(
                                    "title-target",
                                    button
                                        .dropdown_caret(true)
                                        .tooltip("Build profile and project settings")
                                        .dropdown_menu(move |menu, _, cx| {
                                            crate::profiles_view::menu(menu, &view, cx)
                                        }),
                                ));
                            }
                            bar.child(in_title_bar(
                                "title-target",
                                button
                                    .tooltip("Project settings: target, probe, memory and build")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_settings(Page::Target, window, cx);
                                    })),
                            ))
                        })
                        .children(self.branch_button(cx)),
                )
                // Without a project there is nothing to edit or to debug.
                .when(self.folder.is_some(), |bar| {
                    bar.child(
                        div().flex_none().debug_selector(|| "mode".into()).child(
                            TabBar::new("mode")
                                .segmented()
                                .small()
                                .selected_index(usize::from(self.mode == Mode::Debug))
                                .on_click(cx.listener(|this, index: &usize, _, cx| {
                                    this.set_mode([Mode::Edit, Mode::Debug][*index], cx);
                                }))
                                .child(Tab::new().label("Edit"))
                                .child(Tab::new().label("Debug")),
                        ),
                    )
                })
                .child(
                    h_flex()
                        .flex_1()
                        .flex_basis((before - after).max(px(0.)))
                        .justify_end()
                        .gap_2()
                        // The colour alone would tell nothing to many people.
                        .when(lit, |bar| {
                            let state = div().text_xs().text_color(muted).truncate().child(state);
                            bar.child(led(9., color, true)).child(state)
                        })
                        .children(steps.map(|steps| in_title_bar("title-steps", steps)))
                        .children(build.map(|build| in_title_bar("title-build", build)))
                        .when(
                            self.mode == Mode::Edit && !connected && self.folder.is_some(),
                            |bar| {
                                bar.child(in_title_bar(
                                    "title-upload",
                                    Button::new("upload")
                                        .small()
                                        .icon(Icon::empty().path("icons/upload.svg"))
                                        .label("Upload")
                                        .tooltip_with_action(
                                            "Build and upload without debugging",
                                            &WriteProgram,
                                            None,
                                        )
                                        .disabled(self.session.read(cx).is_busy())
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.write_program(window, cx)
                                        })),
                                ))
                            },
                        )
                        .when(self.folder.is_some(), |bar| {
                            bar.child(in_title_bar("title-run", self.run_button(cx)))
                        }),
                ),
        )
    }

    /// The branch, with the commits to send and to get.
    fn branch_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let git = self.git.read(cx);
        git.repository()?;
        let (ours, theirs) = git.snapshot().head.distance.unwrap_or_default();
        let mut label = git.branch_name();
        for (sign, n) in [("↑", ours), ("↓", theirs)] {
            if n > 0 {
                label.push_str(&format!("  {sign}{n}"));
            }
        }
        let waiting = git.snapshot().operation.map(|operation| operation.name());
        let warning = cx.theme().warning;
        let view = cx.entity();
        let button = Button::new("branch")
            .ghost()
            .xsmall()
            .icon(git_icon(Symbol::GitBranch))
            .label(label)
            .dropdown_caret(true)
            .tooltip("Branches, pull and push")
            .dropdown_menu(move |menu, window, cx| branch_menu(menu, &view, window, cx));
        Some(h_flex().gap_2().child(button).children(waiting.map(|name| {
            div()
                .text_xs()
                .text_color(warning)
                .child(format!("{name} in progress"))
        })))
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
            _ => (IconName::Play, "Start debugging"),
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
            Side::Git => self.git_panel.clone().into_any_element(),
        };
        let theme = cx.theme();
        let badge = match self.git.read(cx).snapshot().changes.len() {
            0 => None,
            n => Some(
                h_flex()
                    .justify_center()
                    .min_w(px(16.))
                    .h(px(16.))
                    .px(px(5.))
                    .rounded_full()
                    .bg(theme.primary)
                    .text_color(theme.primary_foreground)
                    .text_size(px(10.))
                    .font_weight(FontWeight::SEMIBOLD)
                    // Thousands of new files must not push the tabs away.
                    .child(if n > 99 { "99+".into() } else { n.to_string() }),
            ),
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
                        .on_click(cx.listener(|this, index: &usize, window, cx| match *index {
                            0 => {
                                this.side = Side::Files;
                                cx.notify();
                            }
                            1 => this.search_project(window, cx),
                            _ => this.show_git(cx),
                        }))
                        // They share the whole row, and the longer ones get more.
                        .child(Tab::new().flex_auto().label("Files"))
                        .child(Tab::new().flex_auto().label("Search"))
                        .child(
                            Tab::new()
                                .flex_auto()
                                .child(h_flex().gap_1().child("Git").children(badge)),
                        ),
                ),
            )
            .child(div().flex_1().overflow_hidden().child(content))
    }

    /// Whether the file tree shows it only to look at.
    fn is_made(&self, path: &Path) -> bool {
        let folder = self.folder.as_deref();
        folder.is_some_and(|folder| {
            path.starts_with(tools::output_folder(folder))
                || crate::built::origin(folder, path).is_some()
        })
    }

    fn file_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // The list keeps these functions. With more than a weak handle, a closed
        // window would stay in memory, together with its clangd.
        let view = cx.weak_entity();
        let menu_view = view.clone();
        let active = self.front().map(|d| d.path());
        let git = self.git.downgrade();
        tree(&self.files, move |index, entry, _, _, cx| {
            let item = entry.item();
            let path = PathBuf::from(item.id.as_str());
            let is_active = active.as_ref() == Some(&path);
            let is_folder = entry.is_folder();
            let (arrow, icon) = match (is_folder, entry.is_expanded()) {
                (true, true) => (Some(Symbol::ChevronDown), Symbol::FolderOpen),
                (true, false) => (Some(Symbol::ChevronRight), Symbol::Folder),
                _ => (None, crate::files::icon(&path)),
            };
            // Files have none, but stand in line with the folders beside them.
            let arrow = div()
                .flex_none()
                .size(ARROW)
                .children(arrow.map(|arrow| Icon::new(arrow).size(ARROW)));
            let view = view.clone();
            let git = git.upgrade();
            let git = git.as_ref().map(|git| git.read(cx));
            let mark = git.and_then(|git| git.mark(&path));
            let ignored = mark.is_none() && git.is_some_and(|git| git.is_ignored(&path));
            let theme = cx.theme();
            let name = match mark {
                Some(kind) if !is_folder || kind == git::Kind::Conflict => color(kind, cx),
                _ if ignored => theme.muted_foreground.opacity(0.7),
                _ => theme.foreground,
            };
            // A folder only says that something inside has changed.
            let mark = mark.map(|kind| {
                if is_folder {
                    div()
                        .size(px(5.))
                        .mr(px(3.5))
                        .rounded_full()
                        .bg(color(kind, cx))
                        .into_any_element()
                } else {
                    letter(kind, cx).into_any_element()
                }
            });
            ListItem::new(index)
                .h(px(27.))
                .py_0()
                .px_3()
                .pl(px(10. + 14. * entry.depth() as f32))
                .when(is_active, |row| row.bg(theme.sidebar_accent))
                .child(
                    h_flex()
                        .gap_2()
                        .text_size(px(13.))
                        .child(
                            h_flex()
                                .flex_none()
                                .gap(px(3.))
                                .text_color(theme.muted_foreground)
                                .child(arrow)
                                .child(Icon::new(icon).xsmall()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(name)
                                .child(item.label.clone()),
                        )
                        .children(mark),
                )
                .on_click(move |_, window, cx| {
                    if !is_folder {
                        view.update(cx, |this, cx| {
                            this.go_to_file(path.clone(), window, cx);
                        })
                        .ok();
                    }
                })
        })
        .context_menu(move |_, entry, menu, _, cx| {
            let Some(menu_view) = menu_view.upgrade() else {
                return menu;
            };
            let path = PathBuf::from(entry.item().id.as_str());
            if menu_view.read(cx).is_made(&path) {
                let shown = path.clone();
                let reveal = PopupMenuItem::new(reveal_label());
                return menu.item(reveal.on_click(move |_, _, cx| cx.reveal_path(&shown)));
            }
            let open_label = menu_view.read(cx).open_external_label(&path);
            let menu = file_menu(
                menu,
                path.clone(),
                entry.is_folder(),
                open_label.into(),
                &menu_view,
            );
            if entry.is_folder() {
                return menu;
            }
            git_menu(menu, path, &menu_view, cx)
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
        let sheets: Vec<_> = self
            .sheets
            .iter()
            .enumerate()
            .map(|(index, sheet)| self.sheet_tab(index, sheet, cx).into_any_element())
            .collect();
        let beside = self.beside();
        let split = (self.documents.len() > 1 && self.sheet.is_none()).then(|| {
            let name = if beside.is_some() {
                "Show one file"
            } else {
                "Two files side by side"
            };
            Button::new("split")
                .ghost()
                .xsmall()
                .icon(Symbol::Columns2)
                .selected(beside.is_some())
                .tooltip_with_action(name, &SplitEditor, None)
                .on_click(cx.listener(|this, _, window, cx| this.split(window, cx)))
        });
        let view = cx.entity();
        let theme = cx.theme();
        let target = theme.primary.opacity(0.18);
        let tabs = h_flex()
            .id("document-tabs")
            .h_full()
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .children(self.documents.iter().zip(marks).enumerate().map(
                |(index, (document, mark))| {
                    let active = index == self.active && self.sheet.is_none();
                    let kind = self.git.read(cx).mark(&document.path());
                    let dragged = DraggedTab {
                        path: document.path(),
                        name: document.name(),
                    };
                    let (menu_view, path) = (view.clone(), document.path());
                    h_flex()
                        .id(("tab", index))
                        .debug_selector(move || format!("tab-{index}"))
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
                        .when(active || beside == Some(index), |tab| {
                            tab.bg(theme.background)
                        })
                        .when(active, |tab| tab.text_color(theme.foreground))
                        .child(Icon::new(crate::files::icon(&document.path())).xsmall())
                        .child(
                            div()
                                .when_some(kind, |name, kind| name.text_color(color(kind, cx)))
                                .child(document.name()),
                        )
                        .child(mark)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.active != index || this.sheet.is_some() {
                                this.leave(cx);
                            }
                            this.activate(index, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _, window, cx| {
                                this.close_tab(index, window, cx)
                            }),
                        )
                        .on_drag(dragged, |tab, _, _, cx| cx.new(|_| tab.clone()))
                        .drag_over::<DraggedTab>(move |tab, _, _, _| tab.bg(target))
                        .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                            this.move_tab(&tab.path, index, cx);
                        }))
                        .context_menu(move |menu, _, cx| tab_menu(menu, &path, &menu_view, cx))
                },
            ))
            .children(sheets)
            // Behind the last tab.
            .child(
                div()
                    .id("after-tabs")
                    .debug_selector(|| "after-tabs".into())
                    .h_full()
                    .flex_1()
                    .drag_over::<DraggedTab>(move |space, _, _, _| space.bg(target))
                    .on_drop(cx.listener(|this, tab: &DraggedTab, _, cx| {
                        this.move_tab(&tab.path, usize::MAX, cx);
                    })),
            );
        let border = theme.border;
        let bar = theme.tab_bar;
        let has_code = self
            .front()
            .is_some_and(|front| ["c", "cpp"].contains(&files::language(&front.path())));
        let around = self.current_function(cx).map(|one| shortened(&one.name));
        let functions = has_code.then(|| {
            Button::new("functions")
                .ghost()
                .xsmall()
                .icon(Symbol::SquareFunction)
                // Where the cursor is, also if the beginning is out of sight.
                .when_some(around, |button, name| button.label(name))
                .tooltip_with_action("Functions in this file", &GoToFunction, None)
                .on_click(cx.listener(|this, _, window, cx| this.go_to_function(window, cx)))
        });
        let buttons = h_flex().flex_none().gap_1().px_2();
        h_flex()
            .h(px(38.))
            .flex_none()
            .bg(bar)
            .border_b_1()
            .border_color(border)
            .child(self.arrows(cx))
            .child(tabs)
            .when(functions.is_some() || split.is_some(), |line| {
                line.child(buttons.children(functions).children(split))
            })
    }

    /// To the places where the user was before, and forward again.
    fn arrows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let back = Button::new("go-back")
            .ghost()
            .xsmall()
            .icon(IconName::ArrowLeft)
            .disabled(!self.places.can_go_back())
            .tooltip_with_action("Back to where you were", &GoBack, None)
            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let forward = Button::new("go-forward")
            .ghost()
            .xsmall()
            .icon(IconName::ArrowRight)
            .disabled(!self.places.can_go_forward())
            .tooltip_with_action("Forward again", &GoForward, None)
            .on_click(cx.listener(|this, _, window, cx| this.go_forward(window, cx)));
        h_flex()
            .flex_none()
            .h_full()
            .px_2()
            .gap_1()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(div().debug_selector(|| "go-back".into()).child(back))
            .child(div().debug_selector(|| "go-forward".into()).child(forward))
    }

    /// The tab of something that is not a file.
    fn sheet_tab(&self, index: usize, sheet: &Sheet, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let active = self.sheet == Some(index);
        let symbol = match sheet {
            Sheet::Compare(_) => Symbol::GitCompare,
            Sheet::Conflict(_) => Symbol::GitMergeConflict,
            Sheet::History(_) => Symbol::GitGraph,
        };
        h_flex()
            .id(("sheet", index))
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
            .child(git_icon(symbol).xsmall())
            .child(sheet.title(cx))
            .child(
                Button::new(("close-sheet", index))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_sheet(index, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sheet = Some(index);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close_sheet(index, window, cx)),
            )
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
        if let Some(sheet) = self.sheet.and_then(|index| self.sheets.get(index)) {
            let view = sheet.view();
            return v_flex()
                .size_full()
                .bg(cx.theme().background)
                .child(self.tabs(cx))
                .child(div().flex_1().min_h_0().child(view))
                .into_any_element();
        }
        if self.front().is_none() {
            return self.empty_page(cx);
        }
        let front = self.pane(self.active, cx).into_any_element();
        let content = match self.beside() {
            None => front,
            Some(beside) => {
                let beside = self.pane(beside, cx).into_any_element();
                let (left, right) = if self.right {
                    (beside, front)
                } else {
                    (front, beside)
                };
                h_resizable("split-editor")
                    .child(
                        resizable_panel()
                            .size_range(px(200.)..Pixels::MAX)
                            .child(left),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(200.)..Pixels::MAX)
                            .child(right),
                    )
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.tabs(cx))
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    /// Which file a half of the editor shows. The one with the commands has a
    /// line in the main color.
    fn pane_title(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let path = self.documents[index].path();
        let active = index == self.active;
        let folder = self.folder.as_deref().unwrap_or(Path::new(""));
        let shown = path.strip_prefix(folder).unwrap_or(&path);
        h_flex()
            .h(px(26.))
            .flex_none()
            .px_3()
            .gap_2()
            .text_xs()
            .border_b_1()
            .border_color(if active { theme.primary } else { theme.border })
            .text_color(if active {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .child(Icon::new(files::icon(&path)).xsmall())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(shown.display().to_string()),
            )
            .child(
                Button::new(("close-pane", index))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Show only the other file")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let (true, Some(other)) = (index == this.active, this.beside()) {
                            this.activate(other, cx);
                        }
                        this.split(window, cx);
                    })),
            )
    }

    /// The build options belong to the whole project, so only its first
    /// CMakeLists.txt has a button for them.
    fn preview_title(&self, path: &Path) -> Option<&'static str> {
        let first = self.folder.as_ref().map(|f| f.join("CMakeLists.txt"));
        let is_other = path.ends_with("CMakeLists.txt") && first.is_none_or(|own| own != path);
        project::preview::title(path).filter(|_| !is_other)
    }

    fn pane(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let document = &self.documents[index];
        let title = self
            .beside()
            .map(|_| self.pane_title(index, cx).into_any_element());
        let size = preferences::get(cx).editor.font_size;
        // The editor keeps its menu, so a strong handle would keep the editor.
        let editor = document.editor.downgrade();
        let is_code = ["c", "cpp"].contains(&files::language(&document.path()));
        v_flex()
            .size_full()
            .children(title)
            .children(document.read_only.map(|origin| {
                let reason =
                    crate::question::notice(crate::question::Tone::Info, origin.reason(), cx);
                div().px_3().py_1().child(reason)
            }))
            .when(crate::config_view::belongs(&document.path()), |panel| {
                let button = Button::new("project-options").label("Project options");
                panel.child(file_bar(button, || Box::new(crate::ShowBuildOptions), cx))
            })
            .when(crate::devices_view::belongs(&document.path()), |panel| {
                let button = Button::new("devices").label("Devices and pins");
                panel.child(file_bar(button, || Box::new(crate::ShowDevices), cx))
            })
            .when_some(self.preview_title(&document.path()), |panel, title| {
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
                            cx.listener(move |this, _, window, cx| {
                                let Some(document) = this.documents.get(index) else {
                                    return;
                                };
                                if document.path().ends_with("CMakeLists.txt") {
                                    this.show_build_options(window, cx);
                                } else {
                                    crate::preview::show(document, window, cx);
                                }
                            }),
                        )),
                )
            })
            .child(
                div()
                    .id(("editor-area", index))
                    .key_context("Code")
                    .flex_1()
                    .overflow_hidden()
                    // Before the editor, which would move the cursor instead.
                    .capture_any_mouse_down(cx.listener(
                        move |this, event: &MouseDownEvent, window, cx| {
                            if this.beside() == Some(index) {
                                this.activate(index, cx);
                            }
                            if let Some(document) = this.documents.get_mut(index) {
                                document.hide_problem(cx);
                            }
                            let Some(document) = this.front() else {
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
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        if let Some(document) = this.documents.get(index) {
                            let row = document.margin_row(event.position, cx);
                            document.set_hovered(row, cx);
                        }
                    }))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if let (Some(document), false) = (this.documents.get(index), hovered) {
                            document.set_hovered(None, cx);
                        }
                    }))
                    .child(
                        Editor::new(&document.editor)
                            .readonly(document.read_only.is_some())
                            .bordered(false)
                            .p_0()
                            .h(relative(1.))
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(size as f32))
                            .context_menu(move |menu, _, cx| match editor.upgrade() {
                                Some(editor) => code_menu(menu, is_code, &editor, cx),
                                None => menu,
                            }),
                    ),
            )
    }

    /// Problems or the output of the compiler, while editing.
    fn lower_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.lower == Lower::Output {
            output_view(self.session.read(cx), cx)
        } else if self.lower == Lower::Serial {
            self.serial.clone().into_any_element()
        } else if self.lower == Lower::Terminal {
            self.shell.clone().into_any_element()
        } else {
            let view = cx.entity();
            let last = self.session.read(cx).last_build();
            let build_failed = last.is_some_and(|last| !last.success && !last.cancelled);
            problems::panel(
                self.assistant.read(cx),
                &self.found_problems(cx),
                build_failed,
                move |path, start, correct, window, cx| {
                    view.update(cx, |this, cx| {
                        this.open_at(path.to_owned(), start, 0, window, cx);
                    });
                    if correct {
                        // The editor has the focus in the next frame.
                        window.on_next_frame(|window, cx| {
                            window.dispatch_action(Box::new(ToggleCodeActions), cx);
                        });
                    }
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
        const PANELS: [Lower; 4] = [
            Lower::Problems,
            Lower::Output,
            Lower::Serial,
            Lower::Terminal,
        ];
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
                    .on_click(cx.listener(|this, index: &usize, window, cx| {
                        this.select_lower(PANELS[*index], cx);
                        if PANELS[*index] == Lower::Terminal {
                            this.shell.update(cx, |shell, cx| shell.focus(window, cx));
                        }
                    }))
                    .child(Tab::new().label("Problems"))
                    .child(Tab::new().label("Build output"))
                    .child(Tab::new().label("Serial"))
                    .child(Tab::new().label("Terminal"))
                    .suffix(div().pr_3().child(close)),
            )
            .when(self.lower == Lower::Problems, |panel| {
                panel.child(self.analysis_line(cx))
            })
            .when(
                matches!(self.lower, Lower::Problems | Lower::Output),
                |panel| panel.children(self.long_path_note(cx)),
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
                        // With less, the number beside Git is cut off.
                        .size_range(px(210.)..px(520.))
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
        let found = self.found_problems(cx);
        let content = match assistant.state() {
            assistant::State::Off => return div(),
            assistant::State::Missing => h_flex().child("Code assistance needs clangd"),
            assistant::State::Failed => h_flex().child("Code assistance has stopped"),
            assistant::State::Running => {
                let kinds = [DiagnosticSeverity::ERROR, DiagnosticSeverity::WARNING];
                let all = problems::all(assistant, &found);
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

    pub(crate) fn toggle_problems(&mut self, cx: &mut Context<Self>) {
        self.lower = if self.lower == Lower::Problems && self.mode == Mode::Edit {
            Lower::Closed
        } else {
            Lower::Problems
        };
        self.set_mode(Mode::Edit, cx);
    }

    /// How full the memories are. After a failed build this would be old.
    fn size_item(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let built = self.session.read(cx).last_build()?.success;
        let report = &self.size.as_ref().filter(|_| built)?.report;
        let theme = cx.theme();
        let (hover, warning) = (theme.sidebar_accent, theme.warning);
        Some(
            div()
                .id("firmware-size")
                .h(px(22.))
                .px_2()
                .flex()
                .items_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|item| item.bg(hover))
                .when(report.nearly_full(), |item| item.text_color(warning))
                .child(report.summary())
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("Show firmware size")
                        .build(window, cx)
                })
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(crate::ShowSize), cx);
                }),
        )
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
            .children(self.size_item(cx))
            .child(div().flex_1())
            .children(
                self.cursor(cx)
                    .map(|p| format!("Line {}, column {}", p.line + 1, p.character + 1)),
            )
            .children(language)
            .child(
                Button::new("terminal")
                    .ghost()
                    .xsmall()
                    .icon(IconName::SquareTerminal)
                    .tooltip_with_action("Terminal", &ToggleTerminal, None)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTerminal), cx)),
            )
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

/// A long name would take the room of the tabs.
fn shortened(name: &str) -> String {
    const LONGEST: usize = 32;
    if name.chars().count() <= LONGEST {
        return name.to_owned();
    }
    let begin: String = name.chars().take(LONGEST - 1).collect();
    format!("{begin}…")
}

/// The menu in the text of a file.
fn code_menu(
    menu: NativeMenu,
    is_code: bool,
    editor: &Entity<EditorState>,
    cx: &App,
) -> NativeMenu {
    let menu = if is_code {
        menu.menu("Who Calls This Function", Box::new(FindCallers))
            .menu("All Uses of This Name", Box::new(FindUses))
            .menu("Rename Everywhere…", Box::new(RenameSymbol))
            .separator()
    } else {
        menu
    };
    default_context_menu(menu, editor.read(cx).context_menu_capabilities())
}

/// What Git knows about a file.
fn git_menu(menu: PopupMenu, path: PathBuf, view: &Entity<Workbench>, cx: &App) -> PopupMenu {
    let git = view.read(cx).git.read(cx);
    let Some(inside) = git.inside(&path) else {
        return menu;
    };
    let menu = menu.item(PopupMenuItem::separator());
    let menu = match git.change(&inside).cloned() {
        Some(change) => menu.item(entry(
            "Show changes",
            Symbol::GitCompare,
            view,
            move |this, window, cx| this.show_change(&change, window, cx),
        )),
        None => menu,
    };
    menu.item(entry(
        "History of this file",
        Symbol::GitGraph,
        view,
        move |this, window, cx| this.show_history(Some(path.clone()), window, cx),
    ))
}

/// A tab on its way to another place.
#[derive(Clone)]
struct DraggedTab {
    path: PathBuf,
    name: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .h(px(30.))
            .px_3()
            .gap_2()
            .rounded(px(6.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_size(px(13.))
            .child(Icon::new(files::icon(&self.path)).xsmall())
            .child(self.name.clone())
    }
}

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in file manager"
    }
}

/// What can be done with the tab of a file, and with the others.
fn tab_menu(menu: PopupMenu, path: &Path, view: &Entity<Workbench>, cx: &App) -> PopupMenu {
    let workbench = view.read(cx);
    let all: Vec<_> = workbench.documents.iter().map(|d| d.path()).collect();
    let Some(index) = all.iter().position(|one| one == path) else {
        return menu;
    };
    let others = all.iter().filter(|one| *one != path).cloned().collect();
    let right = all[index + 1..].to_vec();
    let saved = workbench.documents.iter().filter(|d| !d.modified);
    let saved = saved.map(|d| d.path()).collect();
    let close = |label: &'static str, paths: Vec<PathBuf>| {
        let view = view.clone();
        PopupMenuItem::new(label)
            .disabled(paths.is_empty())
            .on_click(move |_, window, cx| {
                let (view, paths) = (view.clone(), paths.clone());
                // After the menu has given the focus back.
                window.defer(cx, move |window, cx| {
                    view.update(cx, |this, cx| this.close_tabs(paths, window, cx));
                });
            })
    };
    let copy = |label: &'static str, text: String| {
        PopupMenuItem::new(label).on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
    };
    let inside = workbench.folder.as_deref();
    let inside = inside.and_then(|folder| path.strip_prefix(folder).ok());
    let (side_view, side) = (view.clone(), path.to_owned());
    let shown = path.to_owned();
    menu.item(close("Close", vec![path.to_owned()]))
        .item(close("Close others", others))
        .item(close("Close to the right", right))
        .item(close("Close saved", saved))
        .item(close("Close all", all.clone()))
        .item(PopupMenuItem::separator())
        .item(
            PopupMenuItem::new("Open to the side")
                .disabled(all.len() < 2)
                .on_click(move |_, window, cx| {
                    let (view, path) = (side_view.clone(), side.clone());
                    window.defer(cx, move |window, cx| {
                        view.update(cx, |this, cx| this.show_beside(path, window, cx));
                    });
                }),
        )
        .item(PopupMenuItem::separator())
        .item(copy("Copy path", path.display().to_string()))
        .when_some(inside, |menu, inside| {
            menu.item(copy(
                "Copy path in the project",
                inside.display().to_string(),
            ))
        })
        .item(PopupMenuItem::new(reveal_label()).on_click(move |_, _, cx| cx.reveal_path(&shown)))
}

fn file_menu(
    menu: PopupMenu,
    path: PathBuf,
    is_folder: bool,
    open_label: SharedString,
    view: &Entity<Workbench>,
) -> PopupMenu {
    let folder = if is_folder {
        path.clone()
    } else {
        path.parent().unwrap_or(Path::new("")).to_owned()
    };
    type Command = fn(&mut Workbench, PathBuf, &mut Window, &mut Context<Workbench>);
    let item = |label: SharedString, target: &PathBuf, run: Command| {
        let (view, target) = (view.clone(), target.clone());
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let (view, target) = (view.clone(), target.clone());
            // After the menu has given the focus back.
            window.defer(cx, move |window, cx| {
                view.update(cx, |this, cx| run(this, target, window, cx));
            });
        })
    };
    let menu = if is_folder {
        menu
    } else {
        let menu = menu.item(item(
            "Open to the side".into(),
            &path,
            Workbench::open_beside,
        ));
        let menu = menu.item(item(
            "View bytes on disk…".into(),
            &path,
            |_, path, window, cx| crate::byte_view::open(path, window, cx),
        ));
        if crate::files::external_project(&path) {
            let menu = menu
                .item(item(open_label, &path, Workbench::open_external))
                .item(item(
                    "Open with another application…".into(),
                    &path,
                    Workbench::choose_application,
                ));
            let has_program = tools::Tool::CubeMx.is_for_this_system();
            if has_program && crate::vendor_tools::can_generate(&path) {
                let label = "Generate the code again…".into();
                menu.item(item(label, &path, Workbench::ask_to_generate))
            } else {
                menu
            }
        } else {
            menu
        }
    };
    menu.item(item("New file…".into(), &folder, Workbench::new_file))
        .item(item("New folder…".into(), &folder, Workbench::new_folder))
        .item(PopupMenuItem::separator())
        .item(item("Rename…".into(), &path, Workbench::rename))
        .item(item("Move to trash…".into(), &path, Workbench::delete))
        .item(PopupMenuItem::separator())
        .item(item(reveal_label().into(), &path, |_, path, _, cx| {
            cx.reveal_path(&path)
        }))
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_window_title(window, cx);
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
            .on_action(cx.listener(|this, recent: &OpenRecent, window, cx| {
                this.open_recent(&recent.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearRecent, _, cx| this.clear_recent(cx)))
            .on_action(cx.listener(|this, _: &NewFile, window, cx| {
                if let Some(folder) = this.folder.clone() {
                    this.new_file(folder, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &SaveAll, window, cx| {
                this.save_all(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &CloseTab, window, cx| match this.sheet {
                    Some(index) => this.close_sheet(index, window, cx),
                    None => this.close_tab(this.active, window, cx),
                }),
            )
            .on_action(cx.listener(|this, _: &ShowGit, _, cx| this.show_git(cx)))
            .on_action(cx.listener(|this, _: &GitPull, window, cx| this.pull(window, cx)))
            .on_action(cx.listener(|this, _: &GitPush, window, cx| this.push(window, cx)))
            .on_action(cx.listener(|this, _: &GitFetch, _, cx| {
                this.git_do(GitAction::Fetch, cx);
            }))
            .on_action(cx.listener(|this, _: &NewBranch, window, cx| {
                this.new_branch(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StashChanges, window, cx| this.stash(window, cx)))
            .on_action(cx.listener(|this, _: &ShowHistory, window, cx| {
                this.show_history(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FileHistory, window, cx| {
                let path = this.front().map(|document| document.path());
                this.show_history(path, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FileChanges, window, cx| {
                let path = this.front().map(|document| document.path());
                if let Some(path) = path.and_then(|path| this.git.read(cx).inside(&path)) {
                    this.compare(Subject::Working(path), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &WhoWrote, window, cx| this.who_wrote(window, cx)))
            .on_action(cx.listener(|this, _: &CloneRepository, window, cx| {
                this.clone_repository(window, cx);
            }))
            .on_action(cx.listener(|this, _: &QuickOpen, window, cx| this.open_palette(window, cx)))
            .on_action(cx.listener(|this, _: &SearchProject, window, cx| {
                this.search_project(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| {
                this.toggle_terminal(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitEditor, window, cx| this.split(window, cx)))
            .on_action(cx.listener(|this, _: &crate::ReplaceProject, window, cx| {
                this.replace_in_project(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FormatFile, window, cx| {
                this.format(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ToggleComment, window, cx| {
                this.edit_lines(LineCommand::Comment, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::MoveLinesUp, window, cx| {
                this.edit_lines(LineCommand::MoveUp, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::MoveLinesDown, window, cx| {
                this.edit_lines(LineCommand::MoveDown, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::DuplicateLines, window, cx| {
                this.edit_lines(LineCommand::Duplicate, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::NextParameter, _, cx| {
                if !this.front().is_some_and(|front| front.next_parameter(cx)) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::ToggleFold, window, cx| {
                this.toggle_fold(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::FoldAll, window, cx| {
                this.fold_all(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::UnfoldAll, window, cx| {
                this.fold_all(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchHeader, window, cx| {
                this.switch_header(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToFunction, window, cx| {
                this.go_to_function(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToSymbol, window, cx| {
                this.go_to_symbol(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindUses, window, cx| this.find_uses(window, cx)))
            .on_action(cx.listener(|this, _: &FindCallers, window, cx| {
                this.find_callers(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RenameSymbol, window, cx| {
                this.rename_symbol(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_back(window, cx)))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go_forward(window, cx)))
            // The buttons at the side of a mouse, as in a browser.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.go_back(window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.go_forward(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleProblems, _, cx| this.toggle_problems(cx)))
            .on_action(cx.listener(|this, _: &CheckForUpdates, window, cx| {
                updating::look(cx);
                this.open_settings(Page::Updates, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ShowAssistants, window, cx| {
                this.open_settings(Page::Assistants, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.open_settings(Page::Appearance, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenProjectSettings, window, cx| {
                this.open_settings(Page::Target, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenGuide, window, cx| this.open_guide(window, cx)))
            .on_action(cx.listener(|this, _: &EditMode, _, cx| this.set_mode(Mode::Edit, cx)))
            .on_action(cx.listener(|this, _: &DebugMode, _, cx| this.set_mode(Mode::Debug, cx)))
            .on_action(cx.listener(|this, _: &crate::CancelBuild, _, cx| {
                this.session
                    .update(cx, |session, cx| session.cancel_build(cx));
            }))
            .on_action(cx.listener(|this, _: &Build, window, cx| this.build(window, cx)))
            .on_action(cx.listener(|this, _: &crate::ShowSize, window, cx| {
                this.show_size(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::AnalyzeCode, window, cx| {
                this.analyze(Rules::Mistakes, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::CheckMisra, window, cx| {
                this.analyze(Rules::Misra, window, cx);
            }))
            .on_action(cx.listener(Self::generate_cube))
            .on_action(cx.listener(Self::change_drivers))
            .on_action(
                cx.listener(|this, _: &crate::ChooseMisraRules, window, cx| {
                    this.choose_misra_rules(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &crate::ShowBuildPlan, window, cx| {
                this.show_build_plan(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ExportFirmware, window, cx| {
                this.export_firmware(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ShowMemory, window, cx| {
                this.show_memory(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::CreateBoard, window, cx| {
                this.create_board(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ShowProfiles, window, cx| {
                this.show_profiles(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ShowImages, window, cx| {
                this.show_images(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::UpdateDevice, window, cx| {
                this.update_device(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ShowTests, window, cx| {
                this.show_tests(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ShowDevices, window, cx| {
                this.show_devices(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &crate::ShowBuildOptions, window, cx| {
                    this.show_build_options(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &WriteProgram, window, cx| {
                this.write_program(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowSerial, _, cx| this.show_serial(cx)))
            .on_action(cx.listener(|this, _: &Attach, window, cx| this.attach(window, cx)))
            .on_action(cx.listener(|this, _: &SaveState, _, cx| this.save_state(cx)))
            .on_action(cx.listener(|this, _: &OpenState, window, cx| {
                this.open_state(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::IdentifyProgram, window, cx| {
                this.identify_program(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::EraseChip, window, cx| {
                this.ask_to_erase(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ReadOptionBytes, window, cx| {
                this.read_option_bytes(window, cx);
            }))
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
            .child(self.title_bar(window, cx))
            .child(div().flex_1().overflow_hidden().child(self.body(cx)))
            .child(self.status_bar(cx))
            .child(drop_area(self.folder.is_some(), cx))
    }
}

/// A control of the title bar. Windows moves the window with this bar: if nobody
/// takes the press of the mouse, it keeps the release for itself, and the button
/// never hears of a click.
fn in_title_bar(name: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex_none()
        .debug_selector(move || name.into())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(control)
}

/// What the title bar keeps free on its left and on its right: for the buttons
/// of the window and as a margin.
fn beside_title_bar(window: &Window) -> (Pixels, Pixels) {
    let margin = px(12.);
    if cfg!(target_os = "macos") {
        // In full screen, the system shows its buttons in a bar of its own.
        let buttons = if window.is_fullscreen() {
            margin
        } else {
            px(80.)
        };
        return (buttons, END_OF_TITLE_BAR);
    }
    let own = cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. });
    // Minimize, maximize and close.
    let buttons = if own { px(3. * 34.) } else { px(0.) };
    (margin, END_OF_TITLE_BAR + buttons)
}

/// All menus in one, where a whole menu bar would push the middle away.
fn menu_button(braces: Icon) -> impl IntoElement {
    Button::new("menus")
        .ghost()
        .small()
        .icon(braces)
        .label("Blinkwright")
        .dropdown_caret(true)
        .tooltip("All menus")
        .dropdown_menu(|menu, window, cx| {
            let mut menus = cx.get_menus().unwrap_or_default().into_iter();
            // The first one is the menu of the program itself.
            let own = menus.next();
            let menu = menus.fold(menu, |menu, one| {
                menu.submenu(one.name, window, cx, move |menu, window, cx| {
                    add_items(menu, one.items.clone(), window, cx)
                })
            });
            let own = own.map(|own| own.items).unwrap_or_default();
            add_items(menu.separator(), own, window, cx)
        })
}

fn add_items(
    menu: PopupMenu,
    items: Vec<OwnedMenuItem>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    items.into_iter().fold(menu, |menu, item| match item {
        OwnedMenuItem::Separator => menu.separator(),
        OwnedMenuItem::Action {
            name,
            action,
            checked,
            disabled,
            ..
        } => menu.item(
            PopupMenuItem::new(name)
                .action(action)
                .checked(checked)
                .disabled(disabled),
        ),
        OwnedMenuItem::Submenu(one) if one.disabled => {
            menu.item(PopupMenuItem::new(one.name).disabled(true))
        }
        OwnedMenuItem::Submenu(one) => {
            menu.submenu(one.name, window, cx, move |menu, window, cx| {
                add_items(menu, one.items.clone(), window, cx)
            })
        }
        OwnedMenuItem::SystemMenu(_) => menu,
    })
}

/// Above a file that a dialog of ours can also change.
fn file_bar(button: Button, action: fn() -> Box<dyn Action>, cx: &App) -> Div {
    h_flex()
        .px_3()
        .py_1()
        .bg(cx.theme().sidebar)
        .justify_end()
        .child(
            button
                .small()
                .on_click(move |_, window, cx| window.dispatch_action(action(), cx)),
        )
}
