//! A file that both sides have changed, in a tab.

use std::{path::PathBuf, time::Instant};

use git::{Content, Operation, Side};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        diff::{Diff, DiffConflictResolution as Keep, DiffFile, DiffState},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{Action, Git, Refreshed, count, file_label, icon, loading};
use crate::{busy::busy, palette::file_name, workbench::Workbench};

const NAME: &str = "file";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Loading,
    /// The places are marked in the text.
    Marked,
    /// Somebody has resolved everything by hand.
    Resolved,
    /// Only a whole version can be taken. Says which side has deleted it.
    Whole {
        ours: bool,
        theirs: bool,
    },
}

pub struct Conflict {
    path: PathBuf,
    git: Entity<Git>,
    workbench: WeakEntity<Workbench>,
    state: State,
    /// The text that the choices belong to.
    text: String,
    diff: Entity<DiffState>,
    loading: Task<()>,
    since: Instant,
    _subscriptions: Vec<Subscription>,
}

impl Conflict {
    pub fn new(
        path: PathBuf,
        git: Entity<Git>,
        workbench: WeakEntity<Workbench>,
        cx: &mut Context<Self>,
    ) -> Self {
        let diff = cx.new(|cx| DiffState::new([], cx));
        let subscriptions = vec![
            cx.observe(&diff, |_, _, cx| cx.notify()),
            cx.subscribe(&git, |this, _, _: &Refreshed, cx| this.load(cx)),
        ];
        let mut this = Self {
            path,
            git,
            workbench,
            state: State::Loading,
            text: String::new(),
            diff,
            loading: Task::ready(()),
            since: cx.background_executor().now(),
            _subscriptions: subscriptions,
        };
        this.load(cx);
        this
    }

    #[cfg(test)]
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn title(&self) -> SharedString {
        format!("Conflict: {}", file_name(&self.path)).into()
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        let path = self.path.clone();
        let task = cx.background_executor().spawn(async move {
            let text = crate::files::read(&repository.root().join(&path)).ok();
            let gone = |side| matches!(repository.content(&side, &path), Ok(Content::Missing));
            (text, gone(Side::Ours), gone(Side::Theirs))
        });
        self.loading = cx.spawn(async move |this, cx| {
            let (text, ours, theirs) = task.await;
            this.update(cx, |this, cx| {
                this.show(text, ours, theirs, cx);
                cx.notify();
            })
            .ok();
        });
    }

    fn show(&mut self, text: Option<String>, ours: bool, theirs: bool, cx: &mut Context<Self>) {
        let Some(text) = text.filter(|_| !ours && !theirs) else {
            self.state = State::Whole { ours, theirs };
            return;
        };
        // Reading it again must not forget the choices.
        if self.state != State::Loading && text == self.text {
            return;
        }
        let language = crate::files::language(&self.path);
        let file = DiffFile::parse_conflicts(NAME, &text).map(|file| file.with_language(language));
        self.state = match file {
            Ok(file) if !file.conflicts().is_empty() => {
                self.diff.update(cx, |diff, cx| diff.set_files([file], cx));
                State::Marked
            }
            _ => State::Resolved,
        };
        self.text = text;
    }

    /// How many places are decided, and how many there are.
    fn progress(&self, cx: &App) -> (usize, usize) {
        let diff = self.diff.read(cx);
        let all = diff
            .files()
            .first()
            .map_or(0, |file| file.conflicts().len());
        let done = (0..all)
            .filter(|&ix| diff.conflict_resolution(NAME, ix).is_some())
            .count();
        (done, all)
    }

    pub fn resolve_all(&mut self, how: Keep, cx: &mut Context<Self>) {
        let (_, all) = self.progress(cx);
        self.diff.update(cx, |diff, cx| {
            for ix in 0..all {
                diff.resolve_conflict(NAME, ix, Some(how), cx);
            }
        });
    }

    /// Writes the result and tells Git that the conflict is over.
    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match self.state {
            State::Marked => self.diff.read(cx).resolved_text(NAME),
            _ => Some(self.text.clone()),
        };
        let Some(text) = text else { return };
        let (path, before) = (self.path.clone(), self.text.clone());
        self.workbench
            .update(cx, |this, cx| {
                this.finish_conflict(path, &before, text, window, cx)
            })
            .ok();
    }

    /// What both sides are. A rebase turns them around.
    fn sides(&self, cx: &App) -> (String, String) {
        let git = self.git.read(cx);
        let diff = self.diff.read(cx);
        let conflict = diff
            .files()
            .first()
            .and_then(|file| file.conflicts().first());
        let incoming = conflict.map(|c| c.incoming_label().to_string());
        let incoming = incoming.filter(|name| !name.is_empty());
        match git.snapshot().operation {
            Some(Operation::Rebase) => ("new base".into(), "your commit".into()),
            _ => (
                git.branch_name(),
                incoming.unwrap_or_else(|| "other side".into()),
            ),
        }
    }

    fn header(&self, is_waiting: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (done, all) = self.progress(cx);
        let marked = self.state == State::Marked;
        let ready = self.state == State::Resolved || (marked && done == all);
        let muted = theme.muted_foreground;
        let (ours, theirs) = self.sides(cx);
        let take = |id: &'static str, label: String, how: Keep, cx: &mut Context<Self>| {
            Button::new(id)
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.resolve_all(how, cx)))
        };
        v_flex()
            .flex_none()
            .p_3()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .text_size(px(13.))
            .child(
                h_flex()
                    .gap_3()
                    .child(file_label(&self.path, git::Kind::Conflict, cx).overflow_hidden())
                    .when(is_waiting, |row| {
                        row.child(busy("Reading the conflicts", cx))
                    })
                    .when(marked, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{done} of {} decided", count(all, "conflict"))),
                        )
                    })
                    .child(
                        Button::new("edit-conflict")
                            .small()
                            .ghost()
                            .icon(icon(IconName::Pencil))
                            .label("Edit by hand")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let path = this.path.clone();
                                this.workbench
                                    .update(cx, |view, cx| {
                                        view.open_changed_file(&path, 0, window, cx)
                                    })
                                    .ok();
                            })),
                    )
                    .child(
                        Button::new("finish-conflict")
                            .small()
                            .primary()
                            .icon(icon(IconName::Check))
                            .label("Mark as resolved")
                            .disabled(!ready || self.git.read(cx).busy().is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx))),
                    ),
            )
            .when(marked, |header| {
                header.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child("For the whole file"),
                        )
                        .child(take(
                            "all-ours",
                            format!("Accept current ({ours})"),
                            Keep::Current,
                            cx,
                        ))
                        .child(take(
                            "all-theirs",
                            format!("Accept incoming ({theirs})"),
                            Keep::Incoming,
                            cx,
                        ))
                        .child(take("all-both", "Accept both".into(), Keep::Both, cx)),
                )
            })
    }

    /// For files without lines, or that one side has deleted.
    fn whole(
        &self,
        ours_gone: bool,
        theirs_gone: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (ours, theirs) = self.sides(cx);
        let text = match (ours_gone, theirs_gone) {
            (true, true) => "Both sides have renamed or deleted this file.".to_owned(),
            (true, _) => format!(
                "Current ({ours}) has deleted this file, and incoming ({theirs}) has changed it."
            ),
            (_, true) => format!(
                "Incoming ({theirs}) has deleted this file, and current ({ours}) has changed it."
            ),
            _ => "This file is not text, so only one whole version can stay.".to_owned(),
        };
        let take =
            |id: &'static str, name: &str, gone: bool, ours: bool, cx: &mut Context<Self>| {
                let label = if gone {
                    "Delete the file".to_owned()
                } else {
                    format!("Keep the version of {name}")
                };
                Button::new(id)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let action = Action::Take {
                            path: this.path.clone(),
                            ours,
                        };
                        this.git.update(cx, |git, cx| git.start(action, cx));
                    }))
            };
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_4()
            .text_sm()
            .child(
                icon(IconName::GitMergeConflict)
                    .size(px(28.))
                    .text_color(cx.theme().red),
            )
            .child(text)
            .child(
                h_flex()
                    .gap_2()
                    .child(take("take-ours", &ours, ours_gone, true, cx))
                    .when(!(ours_gone && theirs_gone), |row| {
                        row.child(take("take-theirs", &theirs, theirs_gone, false, cx))
                    }),
            )
    }
}

impl Render for Conflict {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_waiting =
            self.state == State::Loading && loading::is_long(self.since, cx.entity_id(), cx);
        let page = v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.header(is_waiting, cx));
        let size = crate::preferences::get(cx).editor.font_size;
        match self.state {
            State::Loading => page.when(is_waiting, |page| page.child(loading::bars(1, cx))),
            State::Whole { ours, theirs } => page.child(self.whole(ours, theirs, cx)),
            State::Resolved => page.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        icon(IconName::CircleCheck)
                            .size(px(28.))
                            .text_color(cx.theme().green),
                    )
                    .child("No conflict is left in the text. Look at it, and mark it as resolved."),
            ),
            State::Marked => page.child(
                div().flex_1().min_h_0().child(
                    Diff::new(&self.diff)
                        .header_visible(false)
                        .text_size(px(size as f32))
                        .size_full(),
                ),
            ),
        }
    }
}
