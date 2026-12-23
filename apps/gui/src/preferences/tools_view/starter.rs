//! A starter uses the same downloads and cancellation controls as Settings.
use std::{path::PathBuf, time::Duration};

use client::setup::{Check, Package, inspect, inspect_board, inspect_chip};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{CubeChip, Starter};

use super::{Preferences, ToolsView, get, megabytes, progress_line};
use crate::{
    preferences::controls::muted,
    question::{Tone, note, notice},
};

/// How often to look for programs that the user installs outside.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// What the project is made from.
#[derive(Clone)]
pub(crate) enum Subject {
    Starter(&'static Starter),
    /// An application of Zephyr for it.
    Board(tools::ZephyrBoard),
    /// CubeMX creates it.
    Cube(CubeChip),
}

pub(crate) struct StarterTools {
    tools: Entity<ToolsView>,
    parent: PathBuf,
    subject: Subject,
    target_set: bool,
    checks: Vec<Check>,
    scan: Option<Task<()>>,
}

pub(crate) fn starter_tools(
    parent: PathBuf,
    subject: Subject,
    target_set: bool,
    cx: &mut App,
) -> Entity<StarterTools> {
    let tools = super::view(cx);
    cx.new(|cx| {
        cx.observe(&tools, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<Preferences>(StarterTools::search)
            .detach();
        let mut panel = StarterTools {
            tools,
            parent,
            subject,
            target_set,
            checks: Vec::new(),
            scan: None,
        };
        panel.search(cx);
        panel.keep_looking(cx);
        panel
    })
}

impl StarterTools {
    /// As on a new computer, for the pictures.
    #[cfg(feature = "measure")]
    pub fn example(&mut self, ask: bool, cx: &mut Context<Self>) {
        for check in &mut self.checks {
            let tool = tools::Tool::ALL.into_iter();
            let tool = tool.into_iter().find(|tool| tool.name() == check.name);
            let download = tool.and_then(tools::download);
            check.found = false;
            check.download_bytes = download.map(|download| download.size);
            check.package = tool
                .zip(download)
                .map(|(tool, download)| Package::new(tool, download));
        }
        // Keeps this state.
        self.scan = Some(Task::ready(()));
        if ask {
            let chosen = self.missing(cx).iter().map(|p| p.tool).collect();
            self.tools.update(cx, |tools, cx| tools.install(chosen, cx));
        }
        cx.notify();
    }

    pub fn can_build(&self) -> bool {
        self.scan.is_none()
            && self.target_set
            && self
                .checks
                .iter()
                .all(|c| c.found || !["build", "create"].contains(&c.purpose))
    }

    /// Whether the program that creates the project is there.
    pub fn can_create(&self) -> bool {
        self.scan.is_none() && self.checks.iter().all(|c| c.found || c.purpose != "create")
    }

    fn inspect(&self, cx: &App) -> Task<Vec<Check>> {
        let parent = self.parent.clone();
        let subject = self.subject.clone();
        let compiler = get(cx).tools.compiler.clone();
        cx.background_executor().spawn(async move {
            match subject {
                Subject::Starter(entry) => inspect(&parent, entry, compiler.as_deref()),
                Subject::Board(board) => inspect_board(&parent, &board, compiler.as_deref()),
                Subject::Cube(chip) => inspect_chip(&chip, compiler.as_deref()),
            }
        })
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let result = self.inspect(cx);
        self.scan = Some(cx.spawn(async move |this, cx| {
            let checks = result.await;
            this.update(cx, |this, cx| {
                this.checks = checks;
                this.scan = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Sees programs that came from the website of a vendor, until this page is
    /// closed.
    fn keep_looking(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let looking = this.update(cx, |this, cx| {
                    let complete = this.checks.iter().all(|check| check.found);
                    let busy = this.scan.is_some() || !this.tools.read(cx).downloads.is_empty();
                    (!complete && !busy).then(|| this.inspect(cx))
                });
                let Ok(looking) = looking else {
                    return;
                };
                let Some(looking) = looking else {
                    continue;
                };
                let checks = looking.await;
                this.update(cx, |this, cx| {
                    let found = |checks: &[Check]| -> Vec<bool> {
                        checks.iter().map(|check| check.found).collect()
                    };
                    if this.scan.is_none() && found(&checks) != found(&this.checks) {
                        this.checks = checks;
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }
}

/// What a program is for, in words for somebody who has never seen it.
fn reason(check: &Check) -> &str {
    match check.purpose {
        "create" => "Creates the project",
        "build" if check.name.starts_with("STM32Cube") => "ST’s drivers for your program",
        "build" if check.name == "Pico SDK" => "The library that your program uses",
        "build" => "Builds your program",
        "ST-LINK flash" => "Writes the program with an ST-LINK",
        "J-Link alternative" | "J-Link debug" => "Only if you use a J-Link",
        "debug" => "Runs and debugs the program",
        other => other,
    }
}

impl StarterTools {
    fn row(&self, index: usize, check: &Check, cx: &App) -> Div {
        let theme = cx.theme();
        let optional = check.purpose.starts_with("J-Link");
        let tool = check.package.map(|package| package.tool);
        let active = tool.and_then(|tool| Some((tool, self.tools.read(cx).downloads.get(&tool)?)));
        let (icon, color) = match check.found {
            true => (IconName::CircleCheck, theme.success),
            false if active.is_some() => (IconName::LoaderCircle, theme.primary),
            false if optional => (IconName::Minus, theme.muted_foreground),
            false => (IconName::CircleAlert, theme.warning),
        };
        let version = check.detected_version.as_deref().or(check.required_version);
        let size = check.download_bytes.map(megabytes);
        let state = match (check.found, size) {
            (true, _) => version.unwrap_or("Installed").to_owned(),
            (false, Some(size)) => format!("{size} MB"),
            (false, None) => version.unwrap_or_default().to_owned(),
        };
        let link = check.website;
        let guide = !check.found
            && check.package.is_none()
            // CubeMX itself installs its packages.
            && !(check.purpose == "build" && check.website == tools::Tool::CubeMx.website());
        let line = h_flex()
            .gap_3()
            .child(Icon::new(icon).small().text_color(color))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .when(!check.found && !optional, |name| {
                                name.font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(check.name.clone()),
                    )
                    .child(muted(reason(check).to_owned(), cx).truncate()),
            )
            .child(muted(state, cx).flex_none())
            .when(guide, |line| {
                line.child(
                    Button::new(("guide", index))
                        .small()
                        .icon(IconName::ExternalLink)
                        .label(if check.purpose == "build" {
                            "Open guide"
                        } else {
                            "Website"
                        })
                        .on_click(move |_, _, cx| cx.open_url(link)),
                )
            });
        let help = check.instructions.filter(|_| !check.found && !optional);
        v_flex()
            .gap_1()
            .child(line)
            .children(active.map(|(tool, active)| progress_line(tool, active, cx)))
            .children(help.map(|help| div().pl(px(28.)).text_xs().child(help)))
    }

    /// Programs that one click installs.
    fn missing(&self, cx: &App) -> Vec<Package> {
        let tools = self.tools.read(cx);
        let packages = self.checks.iter().filter_map(|check| check.package);
        packages
            .filter(|package| !tools.downloads.contains_key(&package.tool))
            .collect()
    }

    /// The page then has its own buttons.
    pub fn asks(&self, cx: &App) -> bool {
        self.tools.read(cx).licence.is_some()
    }

    #[cfg(feature = "measure")]
    pub fn back(&mut self, cx: &mut Context<Self>) {
        self.tools.update(cx, |tools, _| tools.licence = None);
        cx.notify();
    }

    /// The most important button is then the one that installs.
    pub fn can_install(&self, cx: &App) -> bool {
        !self.missing(cx).is_empty() || !self.tools.read(cx).downloads.is_empty()
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let missing = self.missing(cx);
        if !missing.is_empty() {
            let size = missing.iter().filter_map(|p| tools::download(p.tool));
            let size = megabytes(size.map(|download| download.size).sum());
            let label = match missing.len() {
                1 => format!("Install {} ({size} MB)", missing[0].tool.name()),
                count => format!("Install all {count} packages ({size} MB)"),
            };
            let chosen: Vec<_> = missing.iter().map(|package| package.tool).collect();
            return v_flex()
                .gap_2()
                .items_start()
                .child(
                    Button::new("install-missing")
                        .primary()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tools
                                .update(cx, |tools, cx| tools.install(chosen.clone(), cx));
                        })),
                )
                .child(muted(
                    "The official packages, only for your user. No administrator is needed.",
                    cx,
                ));
        }
        if !self.tools.read(cx).downloads.is_empty() {
            return note(
                Tone::Info,
                "Installing",
                "You can create the project now. The installation goes on.",
                cx,
            );
        }
        if !self.target_set {
            return note(
                Tone::Info,
                "Choose a board in the project settings after the creation",
                "",
                cx,
            );
        }
        if self.can_build() {
            let copied = "HAL and CMSIS will be copied into the project’s Drivers folder.";
            let has_drivers = match &self.subject {
                Subject::Starter(entry) => entry.cube.is_some(),
                Subject::Board(_) | Subject::Cube(_) => false,
            };
            let detail = if has_drivers { copied } else { "" };
            return note(Tone::Good, "Ready for the first build", detail, cx);
        }
        if !self.can_create() {
            return note(
                Tone::Warning,
                "The program that creates this project is missing",
                "Install it from its website. This page sees by itself when it is there.",
                cx,
            );
        }
        note(
            Tone::Warning,
            "Something for the build is still missing",
            "Follow the guide below. This page sees by itself when it is there. You can also \
             create the project now, and build it later.",
            cx,
        )
    }
}

impl Render for StarterTools {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(licence) = &self.tools.read(cx).licence {
            return v_flex().child(licence.clone());
        }
        if self.scan.is_some() && self.checks.is_empty() {
            return v_flex()
                .text_sm()
                .child("Looking for the programs that this board needs…");
        }
        let checks = self.checks.iter().enumerate();
        let rows: Vec<_> = checks.map(|(i, check)| self.row(i, check, cx)).collect();
        let problem = self.tools.read(cx).problem.clone();
        v_flex()
            .gap_3()
            .child(self.head(cx))
            .children(problem.map(|text| notice(Tone::Danger, text, cx)))
            .child(
                v_flex()
                    .id("starter-requirements")
                    .max_h(px(270.))
                    .gap_2()
                    .text_sm()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Preferences, starter_tools};
    use gpui_kit::{BorrowAppContext as _, TestAppContext};

    #[gpui_kit::test]
    fn rechecks_the_selected_compiler_without_creating_files(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("blinkwright-check-{}", std::process::id()));
        let panel = cx.update(|cx| {
            crate::preferences::init(None, cx);
            cx.global_mut::<Preferences>().settings.tools.compiler =
                Some(folder.join("missing-gcc"));
            starter_tools(
                folder.clone(),
                super::Subject::Starter(project::starter("emulator").unwrap()),
                true,
                cx,
            )
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let compiler = &panel.read(cx).checks[0];
            assert!(
                !compiler.found && compiler.instructions.is_some() && compiler.package.is_none()
            );
            cx.update_global::<Preferences, _>(|prefs, _| {
                prefs.settings.tools.compiler = Some(std::env::current_exe().unwrap());
            });
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(panel.read(cx).checks[0].found));
        assert!(!folder.exists());
    }
}
