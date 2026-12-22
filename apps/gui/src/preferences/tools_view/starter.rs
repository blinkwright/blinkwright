//! A starter uses the same downloads and cancellation controls as Settings.
use std::path::PathBuf;

use client::setup::{Check, inspect};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    *,
};
use project::Starter;

use super::{Preferences, ToolsView, get, progress_line};

pub(crate) struct StarterTools {
    tools: Entity<ToolsView>,
    parent: PathBuf,
    entry: &'static Starter,
    target_set: bool,
    checks: Vec<Check>,
    scan: Option<Task<()>>,
}

pub(crate) fn starter_tools(
    parent: PathBuf,
    entry: &'static Starter,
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
            entry,
            target_set,
            checks: Vec::new(),
            scan: None,
        };
        panel.search(cx);
        panel
    })
}

impl StarterTools {
    pub fn can_build(&self) -> bool {
        self.scan.is_none()
            && self.target_set
            && self.checks.iter().all(|c| c.found || c.purpose != "build")
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let parent = self.parent.clone();
        let entry = self.entry;
        let compiler = get(cx).tools.compiler.clone();
        let result = cx
            .background_executor()
            .spawn(async move { inspect(&parent, entry, compiler.as_deref()) });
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
}

impl Render for StarterTools {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = v_flex().gap_2().text_sm();
        let mut guides = std::collections::HashSet::new();
        for (index, check) in self.checks.iter().enumerate() {
            let (label, color) = if check.found {
                ("Found", cx.theme().success)
            } else if check.purpose == "build" {
                ("Missing", cx.theme().warning)
            } else {
                ("Optional", cx.theme().muted_foreground)
            };
            let summary = check.summary();
            let description = summary
                .split_once(" · ")
                .map_or(summary.as_str(), |(_, text)| text)
                .to_owned();
            let mut row = h_flex()
                .justify_between()
                .gap_2()
                .child(div().w(px(70.)).text_color(color).child(label))
                .child(div().flex_1().child(description));
            let mut progress = None;
            if let Some(package) = check.package {
                let tool = package.tool;
                if let Some(active) = self.tools.read(cx).downloads.get(&tool) {
                    progress = Some(progress_line(tool, active, cx));
                } else if self.scan.is_none() {
                    row = row.child(
                        Button::new(("install", index))
                            .small()
                            .primary()
                            .label("Install")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tools.update(cx, |tools, cx| tools.install(tool, cx));
                            })),
                    );
                }
            } else if !check.found && guides.insert(check.website) {
                let link = check.website;
                row = row.child(
                    Button::new(("guide", index))
                        .small()
                        .label("Open guide")
                        .on_click(move |_, _, cx| cx.open_url(link)),
                );
            }
            rows = rows.child(row).children(progress);
            if let Some(help) = check.instructions
                && check.purpose == "build"
            {
                rows = rows.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(help),
                );
            }
        }
        let mut panel = v_flex().gap_2().child(
            div()
                .id("starter-requirements")
                .max_h(px(305.))
                .overflow_y_scroll()
                .child(rows),
        );
        if let Some(problem) = &self.tools.read(cx).problem {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(problem.clone()),
            );
        }
        if self.scan.is_some() {
            panel.child(div().text_xs().child("Looking for tools…"))
        } else {
            panel.child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(div().text_xs().child(if !self.target_set {
                        "Choose a board in settings after creation."
                    } else if self.can_build() && self.entry.cube.is_some() {
                        "HAL and CMSIS will be copied into the project’s Drivers folder."
                    } else if self.can_build() {
                        "Build tools found. Creating files alone runs no commands."
                    } else {
                        "Install missing build tools or create files offline."
                    }))
                    .child(
                        Button::new("recheck-starter")
                            .small()
                            .label("Check again")
                            .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    ),
            )
        }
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
                project::starter("emulator").unwrap(),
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
