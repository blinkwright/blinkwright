//! What a project shows while no file is open: in Edit what to do with it, and
//! in Debug how to start.

use std::path::{Path, PathBuf};

use api::{Reason, State};
use gpui_kit::{
    assets::IconName as Symbol,
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex, input::Position, v_flex},
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    Build, QuickOpen, RunOrHalt,
    debug::Tab,
    files,
    led::led,
    preferences::{Page, probe_name},
    start::{card, centered, column, logo},
    workbench::{Mode, Workbench},
};

const MOST_FILES: usize = 7;
/// Where the work on a project most often begins. The first ones come first.
const USUAL: [&str; 10] = [
    "main.c",
    "main.cpp",
    "app_main.c",
    "app_main.cpp",
    "blinkwright.toml",
    "CMakeLists.txt",
    "prj.conf",
    "sdkconfig.defaults",
    "README.md",
    "README.rst",
];

/// Files to open: those that were closed last, then the usual ones.
fn suggested(all: &[PathBuf], closed: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let closed = closed.iter().rev().filter(|path| all.contains(path));
    let usual = USUAL.iter().filter_map(|name| {
        let same = all.iter().filter(|path| path.ends_with(name));
        // Libraries and examples in the project lie deeper.
        same.min_by_key(|path| path.components().count())
    });
    let cube = all.iter().filter(|path| {
        let kind = path.extension().and_then(|kind| kind.to_str());
        matches!(kind, Some("ioc" | "ioc2"))
    });
    for path in closed.chain(usual).chain(cube.take(1)) {
        if !found.contains(path) {
            found.push(path.clone());
        }
    }
    found.truncate(MOST_FILES);
    found
}

impl Workbench {
    pub(crate) fn empty_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = match self.mode {
            Mode::Edit => self.project_page(cx).into_any_element(),
            Mode::Debug => self.debug_page(cx).into_any_element(),
        };
        centered("empty", page, cx).into_any_element()
    }

    fn project_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let folder = self.folder.clone().unwrap_or_default();
        let project = self.project.read(cx).get();
        let name = project.display_name(&folder);
        let chip = match (&project.target.chip, &project.target.board) {
            (chip, _) if !chip.is_empty() => format!(" for the {chip}"),
            (_, board) if !board.is_empty() => format!(" for {board}"),
            _ => String::new(),
        };
        let files = self.file_rows(&folder, cx);
        let actions = [
            card(
                "find-file",
                Symbol::Search,
                "Go to a file or command",
                "Type a part of the name.",
                Some(Box::new(QuickOpen)),
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx))),
            card(
                "build-project",
                Symbol::Hammer,
                "Build",
                "Errors appear beside the code.",
                Some(Box::new(Build)),
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.build(window, cx))),
            card(
                "debug-project",
                Symbol::Play,
                "Start debugging",
                "Build, write to the chip and stop at main.",
                Some(Box::new(RunOrHalt)),
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.run_or_halt(window, cx))),
            card(
                "project-settings",
                Symbol::Settings2,
                "Project settings",
                "Chip, probe and build.",
                None,
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_settings(Page::Target, window, cx);
            })),
        ];
        v_flex()
            .max_w_full()
            .gap_5()
            .child(
                v_flex().child(logo(cx)).child(
                    h_flex()
                        .gap_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(name))
                        .child(div().text_color(muted).child(chip)),
                ),
            )
            .child(
                h_flex()
                    .items_start()
                    .flex_wrap()
                    .gap_x_8()
                    .gap_y_5()
                    .child(column("This project", cx).children(actions))
                    .when(!files.is_empty(), |page| {
                        page.child(column("Open a file", cx).children(files))
                    }),
            )
    }

    fn file_rows(&self, folder: &Path, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.sidebar_accent);
        let row = |(index, path): (usize, PathBuf)| {
            let place = path.strip_prefix(folder).unwrap_or(&path);
            let name = place.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            let parent = place.parent().map(|parent| parent.display().to_string());
            h_flex()
                .id(("open-file", index))
                .debug_selector(|| format!("open-file-{index}"))
                .w_full()
                .gap_3()
                .px_3()
                .py_1p5()
                .rounded_lg()
                .text_sm()
                .cursor_pointer()
                .hover(move |row| row.bg(hover))
                .child(Icon::new(files::icon(&path)).small().text_color(muted))
                .child(div().flex_none().child(name))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_start()
                        .text_xs()
                        .text_color(muted)
                        .children(parent),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open(path.clone(), window, cx);
                }))
        };
        let files = suggested(&self.all_files, &self.closed);
        files.into_iter().enumerate().map(row).collect()
    }

    /// Before debugging how to start, and later why no source is here.
    fn debug_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let busy = session.is_building() || session.is_busy();
        let project = self.project.read(cx).get();
        let theme = cx.theme();
        let (muted, mut color) = (theme.muted_foreground, theme.primary);
        let mut actions = Vec::new();
        let (title, hint) = match session.state() {
            _ if session.is_building() => (
                "Building".to_owned(),
                "The messages of the compiler are below.".to_owned(),
            ),
            State::Busy { action, .. } => (action.clone(), String::new()),
            State::Disconnected if !project.has_target() => {
                actions.push(self.settings_card("Choose the chip", "And the probe.", cx));
                (
                    "Which chip is it?".into(),
                    "Debugging needs the chip or the board of this project.".into(),
                )
            }
            State::Disconnected => {
                let probe = probe_name(&project.debug.probe);
                let chip = match project.target.chip.as_str() {
                    "" => project.target.board.clone(),
                    chip => chip.to_owned(),
                };
                actions = self.debug_actions(cx);
                ("Ready to debug".into(), format!("{chip} · {probe}"))
            }
            State::Running => {
                color = theme.success;
                actions.push(
                    card(
                        "halt",
                        Symbol::Pause,
                        "Halt",
                        "Shows the line where the program is.",
                        Some(Box::new(RunOrHalt)),
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.run_or_halt(window, cx))),
                );
                (
                    "The program is running".into(),
                    "Live Watch and Plot show its variables meanwhile.".into(),
                )
            }
            State::Halted(stop) => {
                if stop.reason == Reason::Fault {
                    color = theme.danger;
                }
                let hint = match session.place() {
                    Some(place) => format!("At line {} of {}", place.line, {
                        let name = place.file.file_name().unwrap_or_default();
                        name.to_string_lossy()
                    }),
                    None => "There is no source code for this place.".into(),
                };
                actions = self.halted_actions(cx);
                ("The program is halted".into(), hint)
            }
        };
        v_flex()
            .w(px(440.))
            .max_w_full()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .text_xl()
                    .child(led(12., color, !busy))
                    .child(title),
            )
            .child(div().text_sm().pb_2().text_color(muted).child(hint))
            .children(actions)
    }

    fn settings_card(
        &self,
        label: &'static str,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        card("debug-settings", Symbol::Settings2, label, hint, None, cx).on_click(cx.listener(
            |this, _, window, cx| {
                this.open_settings(Page::Target, window, cx);
            },
        ))
    }

    fn debug_actions(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        vec![
            card(
                "start-debugging",
                Symbol::Play,
                "Start debugging",
                "Build, write to the chip and stop at main.",
                Some(Box::new(RunOrHalt)),
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.run_or_halt(window, cx))),
            card(
                "attach",
                Symbol::Plug,
                "Attach to the running program",
                "The chip is neither written nor reset.",
                None,
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.attach(window, cx))),
            card(
                "open-state",
                Symbol::FolderOpen,
                "Open a saved state",
                "Look at a halted program without the chip.",
                None,
                cx,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_state(window, cx))),
            self.settings_card("Chip and probe", "Choose what to connect to.", cx),
        ]
    }

    fn halted_actions(&self, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let place = self.session.read(cx).place().cloned();
        let source = place.filter(|place| place.file.is_file()).map(|place| {
            card(
                "show-source",
                Symbol::FileCode,
                "Show the source",
                "Opens the file at this line.",
                None,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let line = place.line.saturating_sub(1);
                this.show(place.file.clone(), Position::new(line, 0), 0, window, cx);
            }))
        });
        let assembly = card(
            "show-assembly",
            Symbol::Cpu,
            "Show the instructions",
            "Works without source code too.",
            None,
            cx,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.bottom
                .update(cx, |bottom, cx| bottom.select(Tab::Assembly, cx));
        }));
        source.into_iter().chain([assembly]).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::suggested;

    #[test]
    fn suggests_the_last_files_and_the_usual_ones() {
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let all = paths(&[
            "/p/Core/Src/adc.c",
            "/p/Core/Src/main.c",
            "/p/Drivers/lib/examples/blink/main.c",
            "/p/CMakeLists.txt",
            "/p/board.ioc",
        ]);
        let closed = paths(&["/p/CMakeLists.txt", "/p/deleted.c", "/p/Core/Src/adc.c"]);
        let expected = paths(&[
            "/p/Core/Src/adc.c",
            "/p/CMakeLists.txt",
            "/p/Core/Src/main.c",
            "/p/board.ioc",
        ]);
        assert_eq!(suggested(&all, &closed), expected);
    }
}
