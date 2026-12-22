//! The list of changes and the commit, beside the editor.

use std::{ops::Range, path::PathBuf, sync::Arc};

use git::{Change, Kind, Operation, Snapshot};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _, DropdownButton},
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, Textarea, TextareaState},
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        spinner::Spinner,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    Action, Git, Refreshed, branch_menu::entry, count, file_label, icon, letter, state::Selection,
};
use crate::workbench::Workbench;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Conflicts,
    Changes,
    New,
}

impl Group {
    const ALL: [Self; 3] = [Self::Conflicts, Self::Changes, Self::New];

    fn of(change: &Change) -> Self {
        if change.conflict {
            Self::Conflicts
        } else if change.is_new() {
            Self::New
        } else {
            Self::Changes
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Conflicts => "Conflicts",
            Self::Changes => "Changes",
            Self::New => "New files",
        }
    }
}

#[derive(Clone, Debug)]
enum Row {
    Title(Group, usize),
    File(Change),
}

pub struct GitPanel {
    git: Entity<Git>,
    workbench: WeakEntity<Workbench>,
    message: Entity<TextareaState>,
    amend: bool,
    /// The message that Git prepared, to notice when the user changed it.
    prepared: Option<String>,
    rows: Arc<Vec<Row>>,
    closed: Vec<Group>,
    selection: Selection,
    /// Reads the message of the last commit.
    last: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl GitPanel {
    pub fn new(
        git: Entity<Git>,
        workbench: WeakEntity<Workbench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder("What does this commit do?")
        });
        let subscriptions = vec![
            cx.subscribe_in(&git, window, |this, _, _: &Refreshed, window, cx| {
                this.refreshed(window, cx);
            }),
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe(&message, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            git,
            workbench,
            message,
            amend: false,
            prepared: None,
            rows: Arc::default(),
            closed: Vec::new(),
            selection: Selection::default(),
            last: Task::ready(()),
            _subscriptions: subscriptions,
        }
    }

    fn refreshed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.git.read(cx).snapshot().clone();
        self.selection = Selection::of(&snapshot);
        self.group(&snapshot);
        // A merge brings its own message, and takes it away again.
        if snapshot.message != self.prepared {
            let typed = self.message.read(cx).value();
            if typed.is_empty() || Some(typed.as_ref()) == self.prepared.as_deref() {
                self.write(snapshot.message.clone().unwrap_or_default(), window, cx);
            }
            self.prepared = snapshot.message.clone();
        }
        cx.notify();
    }

    fn group(&mut self, snapshot: &Snapshot) {
        let mut rows = Vec::new();
        for group in Group::ALL {
            let files: Vec<_> = snapshot
                .changes
                .iter()
                .filter(|c| Group::of(c) == group)
                .collect();
            if files.is_empty() {
                continue;
            }
            rows.push(Row::Title(group, files.len()));
            if !self.closed.contains(&group) {
                rows.extend(files.into_iter().cloned().map(Row::File));
            }
        }
        self.rows = Arc::new(rows);
    }

    fn write(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.message
            .update(cx, |message, cx| message.set_value(text, window, cx));
    }

    /// The text for the commit, for tests too.
    #[cfg(test)]
    pub fn message(&self) -> &Entity<TextareaState> {
        &self.message
    }

    pub fn finished(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(action, Action::Commit { .. } | Action::Proceed(..)) {
            self.write(String::new(), window, cx);
            self.amend = false;
        }
        cx.notify();
    }

    pub fn failed(&mut self, _: &Action, cx: &mut Context<Self>) {
        // The message stays for the next try.
        cx.notify();
    }

    fn set_amend(&mut self, amend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.amend = amend;
        cx.notify();
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        if !amend || !self.message.read(cx).value().is_empty() {
            return;
        }
        let task = cx
            .background_executor()
            .spawn(async move { repository.message("HEAD") });
        self.last = cx.spawn_in(window, async move |this, cx| {
            if let Ok(text) = task.await {
                this.update_in(cx, |this, window, cx| {
                    if this.amend && this.message.read(cx).value().is_empty() {
                        this.write(text, window, cx);
                    }
                })
                .ok();
            }
        });
    }

    pub fn commit(&mut self, push: bool, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message.read(cx).value().trim().to_owned();
        if message.is_empty() {
            self.message
                .update(cx, |message, cx| message.focus(window, cx));
            return;
        }
        let amend = self.amend;
        self.workbench
            .update(cx, |this, cx| this.commit(message, amend, push, window, cx))
            .ok();
    }

    fn start(&self, action: Action, cx: &mut App) {
        self.git.update(cx, |git, cx| git.start(action, cx));
    }

    /// Chooses files for the commit, or takes them out.
    fn choose(&self, changes: &[Change], chosen: bool, cx: &mut App) {
        let paths: Vec<PathBuf> = changes.iter().flat_map(Change::paths).collect();
        self.start(
            if chosen {
                Action::Stage(paths)
            } else {
                Action::Unstage(paths)
            },
            cx,
        );
    }

    fn of_group(&self, group: Group, cx: &App) -> Vec<Change> {
        let changes = &self.git.read(cx).snapshot().changes;
        changes
            .iter()
            .filter(|c| Group::of(c) == group)
            .cloned()
            .collect()
    }

    // Drawing

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let git = self.git.read(cx);
        let busy = git.busy();
        let (ours, theirs) = git.snapshot().head.distance.unwrap_or_default();
        let muted = cx.theme().muted_foreground;
        let Some(view) = self.workbench.upgrade() else {
            return div().into_any_element();
        };
        let tool = |id: &'static str, symbol, tip: String| {
            let button = Button::new(id).ghost().xsmall().icon(icon(symbol));
            button.tooltip(tip).disabled(busy.is_some())
        };
        let run = |run: fn(&mut Workbench, &mut Window, &mut Context<Workbench>)| {
            let view = view.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| run(this, window, cx));
            }
        };
        let named = |name: &str, n: usize| match n {
            0 => name.to_owned(),
            n => format!("{name} {n}"),
        };
        let pull = match theirs {
            0 => "Get new commits from the server".into(),
            n => format!("Get {} from the server", count(n, "new commit")),
        };
        let push = match ours {
            0 => "Send your commits to the server".into(),
            n => format!("Send {} to the server", count(n, "commit")),
        };
        v_flex()
            .child(
                h_flex()
                    .px_2()
                    .pb_1()
                    .gap_1()
                    .child(
                        tool("git-pull", IconName::ArrowDownToLine, pull)
                            .label(named("Pull", theirs))
                            .on_click(run(Workbench::pull)),
                    )
                    .child(
                        tool("git-push", IconName::ArrowUpFromLine, push)
                            .label(named("Push", ours))
                            .on_click(run(Workbench::push)),
                    )
                    .child(div().flex_1())
                    .child(
                        tool(
                            "git-fetch",
                            IconName::RefreshCw,
                            "Look for new commits".into(),
                        )
                        .on_click(run(|this, _, cx| this.git_do(Action::Fetch, cx))),
                    )
                    .child(
                        tool("git-history", IconName::GitGraph, "History".into())
                            .on_click(run(|this, window, cx| this.show_history(None, window, cx))),
                    ),
            )
            .children(busy.map(|busy| {
                h_flex()
                    .px_4()
                    .pt_1()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(Spinner::new().xsmall())
                    .child(div().flex_1().child(format!("{busy}…")))
                    .child(
                        Button::new("git-cancel")
                            .ghost()
                            .xsmall()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.git.read(cx).cancel())),
                    )
            }))
            .into_any_element()
    }

    /// A merge or rebase that waits for the user.
    fn operation(
        &self,
        operation: Operation,
        conflicts: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (color, text) = if conflicts > 0 {
            (
                theme.red,
                format!("{} to resolve", count(conflicts, "conflict")),
            )
        } else {
            (theme.green, "All conflicts are resolved".to_owned())
        };
        let view = self.workbench.clone();
        let abort = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.abort(operation, window, cx))
                .ok();
        };
        v_flex()
            .mx_3()
            .mt_2()
            .p_2()
            .gap_2()
            .rounded(px(6.))
            .border_1()
            .border_color(color.opacity(0.4))
            .bg(color.opacity(0.08))
            .text_xs()
            .child(
                h_flex()
                    .gap_2()
                    .child(icon(IconName::GitMerge).xsmall().text_color(color))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("{} in progress", operation.name())),
                    ),
            )
            .child(div().text_color(theme.muted_foreground).child(text))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("git-continue")
                            .primary()
                            .xsmall()
                            .label(format!("Finish {}", operation.name().to_lowercase()))
                            .disabled(conflicts > 0)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let message = this.message.read(cx).value().to_string();
                                this.workbench
                                    .update(cx, |view, cx| {
                                        view.proceed(operation, message, window, cx)
                                    })
                                    .ok();
                            })),
                    )
                    .child(
                        Button::new("git-abort")
                            .xsmall()
                            .ghost()
                            .label("Cancel it…")
                            .on_click(abort),
                    ),
            )
    }

    fn row(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        match row {
            Row::Title(group, n) => self.title_row(*group, *n, cx).into_any_element(),
            Row::File(change) => self.file_row(index, change, cx).into_any_element(),
        }
    }

    fn title_row(&self, group: Group, n: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let changes = self.of_group(group, cx);
        let staged = changes.iter().filter(|c| c.staged.is_some()).count();
        let whole = changes
            .iter()
            .all(|c| c.staged.is_some() && c.unstaged.is_none());
        let open = !self.closed.contains(&group);
        let theme = cx.theme();
        let color = if group == Group::Conflicts {
            theme.red
        } else {
            theme.foreground
        };
        h_flex()
            .id(group.title())
            .w_full()
            .h(px(28.))
            .px_3()
            .gap_2()
            .text_size(px(12.5))
            .cursor_pointer()
            .child(
                icon(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall()
                .text_color(theme.muted_foreground),
            )
            .when(group == Group::Changes, |row| {
                row.child(
                    Checkbox::new("choose-all")
                        .small()
                        .checked(whole)
                        .indeterminate(staged > 0 && !whole)
                        .tooltip(if whole {
                            "Take all out of the commit"
                        } else {
                            "Put all into the commit"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let changes = this.of_group(group, cx);
                            this.choose(&changes, !whole, cx);
                        })),
                )
            })
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(group.title()),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(n.to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if open {
                    this.closed.push(group);
                } else {
                    this.closed.retain(|closed| *closed != group);
                }
                let snapshot = this.git.read(cx).snapshot().clone();
                this.group(&snapshot);
                cx.notify();
            }))
    }

    fn file_row(&self, index: usize, change: &Change, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (kind, hover) = (change.kind(), theme.sidebar_accent);
        let whole = change.staged.is_some() && change.unstaged.is_none();
        let partly = change.staged.is_some() && change.unstaged.is_some();
        let tip = match (whole, partly) {
            (true, _) => "Take out of the commit",
            (_, true) => "Only a part is in the commit. Click for all of it",
            _ => "Put into the commit",
        };
        let choose = {
            let change = change.clone();
            cx.listener(move |this, _: &bool, _, cx| {
                cx.stop_propagation();
                this.choose(std::slice::from_ref(&change), !whole, cx);
            })
        };
        let open = {
            let change = change.clone();
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.workbench
                    .update(cx, |view, cx| view.show_change(&change, window, cx))
                    .ok();
            })
        };
        let discard = {
            let change = change.clone();
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                let change = vec![change.clone()];
                this.workbench
                    .update(cx, |view, cx| view.discard(change, window, cx))
                    .ok();
            })
        };
        let (menu_change, view) = (change.clone(), self.workbench.clone());
        h_flex()
            .id(("change", index))
            .group("change")
            .w_full()
            .h(px(26.))
            .pl(px(28.))
            .pr_3()
            .gap_2()
            .text_size(px(13.))
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .when(!change.conflict, |row| {
                row.child(
                    Checkbox::new(("choose", index))
                        .small()
                        .checked(whole)
                        .indeterminate(partly)
                        .tooltip(tip)
                        .on_click(choose),
                )
            })
            .child(file_label(&change.path, kind, cx).overflow_hidden())
            .when(!change.conflict && !change.submodule, |row| {
                row.child(
                    div()
                        .invisible()
                        .group_hover("change", |button| button.visible())
                        .child(
                            Button::new(("discard", index))
                                .ghost()
                                .xsmall()
                                .icon(icon(IconName::Undo2))
                                .tooltip(if kind == Kind::New {
                                    "Delete…"
                                } else {
                                    "Discard changes…"
                                })
                                .on_click(discard),
                        ),
                )
            })
            .child(letter(kind, cx))
            .on_click(open)
            .context_menu(move |menu, _, _| match view.upgrade() {
                Some(view) => change_menu(menu, &menu_change, &view),
                None => menu,
            })
    }

    fn commit_box(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let git = self.git.read(cx);
        let snapshot = git.snapshot();
        let busy = git.busy().is_some();
        let written = !self.message.read(cx).value().trim().is_empty();
        let has_commit = snapshot.head.commit.is_some();
        let possible = !self.selection.is_empty() || self.amend;
        let theme = cx.theme();
        let hint = if self.selection.partly > 0 {
            let files = count(self.selection.partly, "file");
            Some(format!("Only a part of {files} is chosen."))
        } else if self.selection.staged > 0 && !self.selection.known.is_empty() {
            Some(format!(
                "{} not chosen.",
                count(self.selection.known.len(), "change")
            ))
        } else {
            None
        };
        let main = Button::new("commit")
            .primary()
            .label(self.selection.label(self.amend))
            .tooltip(if written {
                "Save the chosen changes as a commit"
            } else {
                "Write a message first"
            })
            .on_click(cx.listener(|this, _, window, cx| this.commit(false, window, cx)));
        let view = cx.entity();
        v_flex()
            .flex_none()
            .p_3()
            .gap_2()
            .border_t_1()
            .border_color(theme.border)
            .child(Textarea::new(&self.message).text_size(px(13.)))
            .children(hint.map(|hint| {
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(icon(IconName::Info).xsmall())
                    .child(hint)
            }))
            .when(has_commit && snapshot.operation.is_none(), |panel| {
                panel.child(
                    Checkbox::new("amend")
                        .small()
                        .label("Change the last commit")
                        .checked(self.amend)
                        .on_click(cx.listener(|this, amend: &bool, window, cx| {
                            this.set_amend(*amend, window, cx);
                        })),
                )
            })
            .child(
                DropdownButton::new("commit-button")
                    .button(main.flex_1())
                    .primary()
                    .disabled(busy || !possible)
                    .w_full()
                    .dropdown_menu(move |menu, _, _| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new("Commit and push")
                                .icon(icon(IconName::ArrowUpFromLine))
                                .on_click(move |_, window, cx| {
                                    let view = view.clone();
                                    window.defer(cx, move |window, cx| {
                                        view.update(cx, |this, cx| this.commit(true, window, cx));
                                    });
                                }),
                        )
                    }),
            )
    }

    /// In the middle of an empty panel: what is missing and what to do.
    fn empty(
        &self,
        symbol: IconName,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        cx: &App,
    ) -> Div {
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .p_5()
            .gap_3()
            .text_center()
            .child(
                icon(symbol)
                    .size(px(28.))
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title.into()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(text.into()),
            )
    }
}

fn change_menu(menu: PopupMenu, change: &Change, view: &Entity<Workbench>) -> PopupMenu {
    let copy = || (change.clone(), change.path.clone());
    let menu = if change.conflict {
        menu
    } else {
        let (change, _) = copy();
        menu.item(entry(
            "Show changes",
            IconName::GitCompare,
            view,
            move |this, window, cx| {
                this.show_change(&change, window, cx);
            },
        ))
    };
    let menu = if change.kind() == Kind::Deleted {
        menu
    } else {
        let (_, path) = copy();
        menu.item(entry(
            "Open file",
            IconName::FileText,
            view,
            move |this, window, cx| {
                this.open_changed_file(&path, 0, window, cx);
            },
        ))
    };
    let menu = if change.is_new() {
        let (_, path) = copy();
        menu.item(entry(
            "Never commit it (.gitignore)",
            IconName::EyeOff,
            view,
            move |this, window, cx| {
                this.ignore(&path, window, cx);
            },
        ))
    } else {
        let (_, path) = copy();
        menu.item(entry(
            "History of this file",
            IconName::GitGraph,
            view,
            move |this, window, cx| {
                let root = this
                    .git
                    .read(cx)
                    .repository()
                    .map(|git| git.root().join(&path));
                this.show_history(root, window, cx);
            },
        ))
    };
    if change.conflict || change.submodule {
        return menu;
    }
    let (change, _) = copy();
    let label = if change.is_new() {
        "Delete…"
    } else {
        "Discard changes…"
    };
    menu.item(PopupMenuItem::separator()).item(entry(
        label,
        IconName::Undo2,
        view,
        move |this, window, cx| {
            this.discard(vec![change.clone()], window, cx);
        },
    ))
}

impl Render for GitPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let git = self.git.read(cx);
        let snapshot = git.snapshot().clone();
        let panel = v_flex().size_full().gap_1();
        if let Some(problem) = git.problem() {
            let text = problem.to_string();
            return panel.child(
                self.empty(
                    IconName::CircleAlert,
                    "Git cannot read this project",
                    text,
                    cx,
                )
                .child(
                    Button::new("git-again")
                        .small()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.git.update(cx, |git, cx| git.refresh(cx))
                        })),
                ),
            );
        }
        if git.repository().is_none() {
            if !git.is_known() {
                return panel;
            }
            let text = "Keep every version of your firmware, try ideas in branches and work together \
                        with others.";
            let create = Button::new("git-create")
                .primary()
                .small()
                .icon(icon(IconName::GitBranchPlus));
            return panel.child(
                self.empty(IconName::GitBranch, "No version control yet", text, cx)
                    .child(
                        create
                            .label("Create a repository")
                            .on_click(cx.listener(|this, _, _, cx| this.start(Action::Create, cx))),
                    ),
            );
        }
        let rows = self.rows.clone();
        let list = if rows.is_empty() {
            let (_, theirs) = snapshot.head.distance.unwrap_or_default();
            let text = if theirs > 0 {
                "The server has new commits. Pull them with the arrow above."
            } else {
                "Files that you change appear here."
            };
            self.empty(IconName::CircleCheck, "Nothing has changed", text, cx)
                .into_any_element()
        } else {
            uniform_list(
                "changes",
                rows.len(),
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    range
                        .map(|index| this.row(index, &rows[index], cx))
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .into_any_element()
        };
        let conflicts = snapshot.conflicts();
        panel
            .child(self.header(cx))
            .children(
                snapshot
                    .operation
                    .map(|operation| self.operation(operation, conflicts, cx)),
            )
            .child(list)
            .when(snapshot.operation.is_none(), |panel| {
                panel.child(self.commit_box(cx))
            })
    }
}
