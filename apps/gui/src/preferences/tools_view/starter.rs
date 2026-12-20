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
    checks: Vec<Check>,
    scan: Option<Task<()>>,
}

pub(crate) fn starter_tools(
    parent: PathBuf,
    entry: &'static Starter,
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
            checks: Vec::new(),
            scan: None,
        };
        panel.search(cx);
        panel
    })
}

impl StarterTools {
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
            let mut row = h_flex()
                .justify_between()
                .gap_2()
                .child(div().flex_1().child(check.summary()));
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
            if let Some(help) = check.instructions {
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
                    .child(div().text_xs().child("You can create files offline."))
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
            starter_tools(folder.clone(), project::starter("emulator").unwrap(), cx)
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
