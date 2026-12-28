//! Optional build tool versions in Project settings → What it needs.
use super::{ProjectForm, Tone, busy, heading, muted, question};
use crate::preferences::{Page, dialog::RevealResult};
use client::lock::{self, Action};
use gpui_kit::{
    component::{Sizable as _, button::Button, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use std::path::Path;

#[derive(Default)]
pub(super) struct State {
    working: Option<&'static str>,
    result: Option<Result<String, String>>,
}

impl ProjectForm {
    fn run_lock(&mut self, action: Action, window: WindowId, cx: &mut Context<Self>) {
        let Some(folder) = self.project.read(cx).folder().map(Path::to_owned) else {
            return;
        };
        if self.locked.working.is_some() {
            return;
        }
        self.locked.working = Some(match action {
            Action::Cache => "Copying installed packages",
            Action::Restore => "Restoring missing packages",
            Action::Save => "Saving build versions",
            Action::Check => "Checking build tools",
            Action::Pause | Action::Resume => "Changing build settings",
        });
        cx.notify();
        let work =
            cx.background_spawn(
                async move { lock::run(&folder, action).map(|report| report.message) },
            );
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.locked.working = None;
                if result.is_ok() && action == Action::Restore {
                    this.needs = None;
                }
                this.locked.result = Some(result);
                cx.emit(RevealResult(Page::Needs, window));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn build_lock(&self, folder: &Path, cx: &mut Context<Self>) -> AnyElement {
        let view = v_flex().gap_2().child(heading("Build tool versions", cx));
        if let Some(text) = self.locked.working {
            return view.child(busy(text, cx)).into_any_element();
        }
        let active = folder.join(tools::lock::FILE).is_file();
        let paused = folder.join(lock::PAUSED).is_file();
        let button = |label: &'static str, action| {
            Button::new(label)
                .small()
                .debug_selector(move || label.to_owned())
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run_lock(action, window.window_handle().window_id(), cx)
                }))
        };
        let text = if active {
            "Builds require the saved versions. An offline copy of managed packages can take several GB."
        } else if paused {
            "Builds use the usual settings. Resume to require the saved versions again."
        } else {
            "Save the current versions to use them for this project even when your settings change."
        };
        view.child(muted(text, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(active, |row| {
                        row.child(button("Check versions", Action::Check))
                            .child(button("Keep offline", Action::Cache))
                            .child(button("Restore missing", Action::Restore))
                            .child(button("Pause", Action::Pause))
                    })
                    .when(!active && paused, |row| {
                        row.child(button("Resume", Action::Resume))
                    })
                    .when(!active && !paused, |row| {
                        row.child(button("Save versions", Action::Save))
                    }),
            )
            .children(self.locked.result.as_ref().map(|message| {
                (match message {
                    Ok(text) => question::notice(Tone::Good, text.clone(), cx),
                    Err(text) => question::notice(Tone::Warning, text.clone(), cx),
                })
                .debug_selector(|| "lock-result".into())
            }))
            .into_any_element()
    }
}
