//! The user selects a package and a folder for every operation.
use super::{Progressing, ToolsView, busy, heading, muted, size_name};
use crate::preferences::{Page, dialog::RevealResult};
use crate::question::{Tone, notice};
use gpui_kit::{
    component::{
        Sizable as _,
        button::Button,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    *,
};
use std::sync::{Arc, atomic::Ordering};
use tools::archives::{self, Action};

#[derive(Default)]
pub(super) struct State {
    selected: Option<&'static str>,
    pub(super) working: Option<Arc<Progressing>>,
    message: Option<Result<String, String>>,
}

impl ToolsView {
    fn archive(
        &mut self,
        action: Action,
        id: &'static str,
        reveal: RevealResult,
        cx: &mut Context<Self>,
    ) {
        if self.archives.working.is_some() {
            return;
        }
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                match action {
                    Action::Save => "Save here",
                    Action::Check => "Check here",
                    Action::Install => "Install from here",
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut folders))) = answer.await else {
                return;
            };
            let Some(folder) = folders.pop() else { return };
            let progress = Arc::new(Progressing::default());
            let Ok(Some(watch)) = this.update(cx, |this, cx| {
                if this.archives.working.is_some() {
                    return None;
                }
                this.archives.working = Some(progress.clone());
                this.archives.message = None;
                cx.notify();
                Some(Self::redraw(cx))
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    archives::run(action, id, &folder, |bytes| {
                        progress.bytes.store(bytes, Ordering::Relaxed);
                        !progress.cancelled.load(Ordering::Relaxed)
                    })
                })
                .await;
            drop(watch);
            this.update(cx, |this, cx| {
                this.archives.working = None;
                if result.is_ok() && action == Action::Install {
                    this.search(cx);
                }
                let verb = match action {
                    Action::Save => "Saved",
                    Action::Check => "Verified",
                    Action::Install => "Installed",
                };
                this.archives.message = Some(
                    result
                        .map(|path| format!("{verb} {id} in {}", path.display()))
                        .map_err(|why| format!("{id}. {}", storage::explain(&why))),
                );
                cx.emit(reveal);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn archives(&self, sdk: bool, cx: &mut Context<Self>) -> Div {
        let view = v_flex().pt_3().gap_2().child(heading(
            if sdk {
                "Offline SDKs and drivers"
            } else {
                "Offline tools"
            },
            cx,
        ));
        if let Some(progress) = &self.archives.working {
            let size = size_name(progress.bytes.load(Ordering::Relaxed));
            let cancel = progress.clone();
            return view.child(
                h_flex()
                    .gap_2()
                    .child(busy(
                        format!(
                            "Processing {} · {size}",
                            self.archives.selected.unwrap_or_default()
                        ),
                        cx,
                    ))
                    .child(
                        Button::new("stop-archive")
                            .small()
                            .label("Cancel")
                            .on_click(move |_, _, _| {
                                cancel.cancelled.store(true, Ordering::Relaxed)
                            }),
                    ),
            );
        }
        let items = archives::catalog()
            .packages
            .iter()
            .filter(move |p| p.tool.is_sdk() == sdk);
        let selected = items.clone().find(|p| Some(p.id) == self.archives.selected);
        let entity = cx.weak_entity();
        let label = |p: &archives::Package| format!("{} · {}", p.id, size_name(p.bytes));
        let current = selected
            .map(label)
            .unwrap_or_else(|| "Choose a package".into());
        let selected = selected.map(|p| p.id);
        let choose = Button::new("archive-choice")
            .small()
            .label(current)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for package in items.clone() {
                    let entity = entity.clone();
                    let id = package.id;
                    menu = menu.item(
                        PopupMenuItem::new(label(package))
                            .checked(Some(id) == selected)
                            .on_click(move |_, _, cx| {
                                entity
                                    .update(cx, |this, cx| {
                                        this.archives.selected = Some(id);
                                        this.archives.message = None;
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    );
                }
                menu.scrollable(true).max_h(px(320.))
            });
        let mut row = h_flex().flex_wrap().gap_2().child(choose);
        if let Some(id) = selected {
            for (name, action) in [
                ("Save archive", Action::Save),
                ("Check archive", Action::Check),
                ("Install offline", Action::Install),
            ] {
                row = row.child(Button::new(name).small().label(name).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let page = if sdk { Page::Packages } else { Page::Tools };
                        let reveal = RevealResult(page, window.window_handle().window_id());
                        this.archive(action, id, reveal, cx)
                    },
                )));
            }
        }
        view.child(muted("Choose one package to save to a folder or USB drive. You can install it later without internet access.", cx))
            .child(row)
            .children(selected.and(self.archives.message.as_ref()).map(|message| match message {
                Ok(text) => notice(Tone::Good, text.clone(), cx),
                Err(text) => notice(Tone::Warning, text.clone(), cx),
            }))
    }
}
