//! Commits, branches and what each commit changed, in a tab.

use crate::busy::working;
use std::{ops::Range, path::PathBuf, sync::Arc, time::Duration};

use git::{
    Branch, Commit, File, Scope,
    graph::{self, End},
};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        resizable::{h_resizable, resizable_panel, v_resizable},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    Action, Git, Refreshed, Subject, Target, ago,
    branch_menu::{branch_actions, entry},
    count, file_label, icon, letter, now,
};
use crate::workbench::Workbench;

const PAGE: usize = 300;
const ROW: Pixels = px(28.);
const COLUMN: f32 = 14.;
/// Wider pictures would push the texts away.
const COLUMNS: usize = 10;
const SEARCH_AFTER: Duration = Duration::from_millis(250);

struct Details {
    message: String,
    files: Vec<File>,
}

pub struct History {
    git: Entity<Git>,
    workbench: WeakEntity<Workbench>,
    scope: Scope,
    search: Entity<InputState>,
    commits: Arc<Vec<Commit>>,
    rows: Arc<Vec<graph::Row>>,
    /// The last page was not full.
    complete: bool,
    problem: Option<SharedString>,
    selected: Option<Commit>,
    details: Option<Details>,
    loading: Task<()>,
    looking: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl History {
    pub fn new(
        file: Option<PathBuf>,
        git: Entity<Git>,
        workbench: WeakEntity<Workbench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search in the messages"));
        let subscriptions = vec![
            cx.subscribe(&git, |this, _, _: &Refreshed, cx| {
                this.load(Duration::ZERO, cx)
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.load(SEARCH_AFTER, cx);
                }
            }),
        ];
        let mut this = Self {
            git,
            workbench,
            scope: file.map_or(Scope::All, Scope::File),
            search,
            commits: Arc::default(),
            rows: Arc::default(),
            complete: true,
            problem: None,
            selected: None,
            details: None,
            loading: Task::ready(()),
            looking: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.load(Duration::ZERO, cx);
        this
    }

    pub fn title(&self) -> SharedString {
        match &self.scope {
            Scope::File(path) => format!("History: {}", crate::palette::file_name(path)).into(),
            _ => "History".into(),
        }
    }

    pub fn show(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.load(Duration::ZERO, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn commits(&self) -> &[Commit] {
        &self.commits
    }

    #[cfg(feature = "measure")]
    pub fn select_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(commit) = self.commits.get(index).cloned() {
            self.select(commit, cx);
        }
    }

    /// Reads as many commits as are shown now, or the first page.
    fn load(&mut self, after: Duration, cx: &mut Context<Self>) {
        let count = self.commits.len().max(PAGE);
        self.read(0, count, after, cx);
    }

    fn read(&mut self, skip: usize, count: usize, after: Duration, cx: &mut Context<Self>) {
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        let (scope, search) = (
            self.scope.clone(),
            self.search.read(cx).value().trim().to_owned(),
        );
        let before = self.commits.clone();
        self.loading = cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let read = cx.background_executor().spawn(async move {
                let new = repository.log(&scope, &search, skip, count)?;
                let complete = new.len() < count;
                let mut commits = before[..skip.min(before.len())].to_vec();
                commits.extend(new);
                // Without all parents in the list, lines would lead nowhere.
                let lines = search.is_empty() && !matches!(scope, Scope::File(_));
                let rows = if lines {
                    graph::rows(&commits)
                } else {
                    Vec::new()
                };
                Ok::<_, git::Error>((commits, rows, complete))
            });
            let read = read.await;
            this.update(cx, |this, cx| {
                match read {
                    Ok((commits, rows, complete)) => {
                        this.problem = None;
                        this.commits = Arc::new(commits);
                        this.rows = Arc::new(rows);
                        this.complete = complete;
                    }
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn select(&mut self, commit: Commit, cx: &mut Context<Self>) {
        self.details = None;
        self.selected = Some(commit.clone());
        cx.notify();
        let Some(repository) = self.git.read(cx).repository().cloned() else {
            return;
        };
        let task = cx.background_executor().spawn(async move {
            Ok::<_, git::Error>(Details {
                message: repository.message(&commit.id)?,
                files: repository.files(&commit)?,
            })
        });
        self.looking = cx.spawn(async move |this, cx| {
            let details = task.await;
            this.update(cx, |this, cx| {
                match details {
                    Ok(details) => this.details = Some(details),
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        });
    }

    // Branches on the left

    fn branch_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let git = self.git.read(cx);
        let branches = git.branches().clone();
        let group = |title: &'static str, symbol: IconName, test: fn(&Branch) -> bool| {
            let list: Vec<_> = branches.iter().filter(|b| test(b)).cloned().collect();
            (title, symbol, list)
        };
        let groups = [
            group("On this computer", IconName::GitBranch, |b| {
                !b.is_remote() && !b.is_tag()
            }),
            group("On the server", IconName::Cloud, Branch::is_remote),
            group("Tags", IconName::Tag, Branch::is_tag),
        ];
        let theme = cx.theme();
        let (muted, border, sidebar) = (theme.muted_foreground, theme.border, theme.sidebar);
        let all = self.branch_row(
            "all-branches".into(),
            IconName::GitGraph,
            "All branches",
            Scope::All,
            false,
            cx,
        );
        let mut list = v_flex()
            .id("branches")
            .size_full()
            .overflow_y_scroll()
            .py_2()
            .bg(sidebar)
            .border_r_1()
            .border_color(border)
            .child(all);
        for (title, symbol, branches) in groups {
            if branches.is_empty() {
                continue;
            }
            list = list.child(
                div()
                    .px_3()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .text_color(muted)
                    .child(title),
            );
            for branch in branches {
                let id = ElementId::from(SharedString::from(branch.full.clone()));
                let scope = Scope::Branch(branch.full.clone());
                let row = self.branch_row(id, symbol, &branch.name, scope, branch.current, cx);
                let (view, git) = (self.workbench.clone(), self.git.clone());
                list = list.child(row.context_menu(move |menu, _, cx| {
                    let Some(view) = view.upgrade() else {
                        return menu;
                    };
                    let git = git.read(cx);
                    branch_actions(
                        menu,
                        &branch,
                        &git.branch_name(),
                        &git.snapshot().remotes,
                        &view,
                    )
                }));
            }
        }
        list
    }

    fn branch_row(
        &self,
        id: ElementId,
        symbol: IconName,
        name: &str,
        scope: Scope,
        current: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let (hover, muted, primary) = (theme.sidebar_accent, theme.muted_foreground, theme.primary);
        let selected = self.scope == scope;
        h_flex()
            .id(id)
            .h(px(26.))
            .flex_none()
            .px_3()
            .gap_2()
            .text_size(px(13.))
            .cursor_pointer()
            .when(selected, |row| row.bg(hover))
            .hover(move |row| row.bg(hover))
            .child(
                icon(symbol)
                    .xsmall()
                    .text_color(if current { primary } else { muted }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(current, |name| name.font_weight(FontWeight::BOLD))
                    .child(name.to_owned()),
            )
            .when(current, |row| {
                row.child(icon(IconName::Check).xsmall().text_color(primary))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.show(scope.clone(), cx)))
    }

    // Commits in the middle

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let scope: SharedString = match &self.scope {
            Scope::All => "All branches".into(),
            Scope::Branch(name) => name.splitn(3, '/').last().unwrap_or(name).to_owned().into(),
            Scope::File(path) => path.display().to_string().into(),
        };
        let file = matches!(self.scope, Scope::File(_));
        h_flex()
            .h(px(40.))
            .flex_none()
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .text_size(px(13.))
            .child(
                div().w(px(260.)).child(
                    Input::new(&self.search)
                        .small()
                        .cleanable(true)
                        .prefix(icon(IconName::Search).xsmall().text_color(muted)),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(scope),
            )
            .when(file, |bar| {
                bar.child(
                    Button::new("whole-history")
                        .ghost()
                        .small()
                        .label("Whole project")
                        .on_click(cx.listener(|this, _, _, cx| this.show(Scope::All, cx))),
                )
            })
    }

    fn commit_row(&self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (hover, muted) = (theme.sidebar_accent, theme.muted_foreground);
        let Some(commit) = self.commits.get(index).cloned() else {
            return h_flex()
                .id("more-commits")
                .h(ROW)
                .justify_center()
                .child(
                    Button::new("load-more")
                        .ghost()
                        .xsmall()
                        .label("Show older commits")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.read(this.commits.len(), PAGE, Duration::ZERO, cx);
                        })),
                )
                .into_any_element();
        };
        let selected = self
            .selected
            .as_ref()
            .is_some_and(|other| other.id == commit.id);
        let picture = self
            .rows
            .get(index)
            .map(|row| lanes(row.clone(), commit.head, cx));
        let (view, menu_commit) = (self.workbench.clone(), commit.clone());
        let chips = commit
            .refs
            .iter()
            .map(|name| chip(name, cx).into_any_element());
        let chips: Vec<_> = chips.collect();
        h_flex()
            .id(("commit", index))
            .h(ROW)
            .w_full()
            .px_3()
            .gap_2()
            .text_size(px(13.))
            .cursor_pointer()
            .when(selected, |row| row.bg(hover))
            .hover(move |row| row.bg(hover))
            .children(picture)
            // In a narrow window the names go first, not the columns after them.
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap_2()
                    .children(chips)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(60.))
                            .truncate()
                            .when(commit.head, |text| text.font_weight(FontWeight::BOLD))
                            .child(commit.subject.clone()),
                    ),
            )
            .child(
                div()
                    .w(px(130.))
                    .flex_none()
                    .truncate()
                    .text_color(muted)
                    .child(commit.author.clone()),
            )
            .child(
                div()
                    .w(px(100.))
                    .flex_none()
                    .text_xs()
                    .text_color(muted)
                    .child(ago(commit.time, now)),
            )
            .on_click({
                let commit = commit.clone();
                cx.listener(move |this, _, _, cx| this.select(commit.clone(), cx))
            })
            .context_menu(move |menu, _, _| match view.upgrade() {
                Some(view) => commit_menu(menu, &menu_commit, &view),
                None => menu,
            })
            .into_any_element()
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let text = match &self.problem {
            Some(problem) => problem.clone(),
            None if self.commits.is_empty() => {
                if self.search.read(cx).value().is_empty() {
                    "No commits yet.".into()
                } else {
                    "No message contains this text.".into()
                }
            }
            None => {
                let rows = self.commits.len() + usize::from(!self.complete);
                let now = now();
                return uniform_list(
                    "commits",
                    rows,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        range
                            .map(|index| this.commit_row(index, now, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .into_any_element();
            }
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(text)
            .into_any_element()
    }

    // The chosen commit below

    fn detail_view(&self, commit: &Commit, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, hover) = (theme.muted_foreground, theme.border, theme.sidebar_accent);
        let id = commit.id.clone();
        let text = v_flex()
            .id("commit-message")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(
                        Button::new("copy-commit")
                            .ghost()
                            .xsmall()
                            .icon(icon(IconName::Copy))
                            .label(commit.short().to_owned())
                            .tooltip("Copy the complete number")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{} <{}>", commit.author, commit.email)),
                    )
                    .child(div().flex_none().child(ago(commit.time, now()))),
            )
            .child(
                div().text_size(px(13.)).child(
                    self.details
                        .as_ref()
                        .map_or(commit.subject.clone(), |d| d.message.clone()),
                ),
            );
        let files = self
            .details
            .as_ref()
            .map_or(&[][..], |details| &details.files);
        let rows = files.iter().enumerate().map(|(index, file)| {
            let (commit, open) = (commit.clone(), file.clone());
            h_flex()
                .id(("commit-file", index))
                .h(px(26.))
                .flex_none()
                .px_3()
                .gap_2()
                .text_size(px(13.))
                .cursor_pointer()
                .hover(move |row| row.bg(hover))
                .child(file_label(&file.path, file.kind, cx).overflow_hidden())
                .child(letter(file.kind, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let subject = Subject::Commit {
                        commit: commit.clone(),
                        file: open.clone(),
                    };
                    this.workbench
                        .update(cx, |view, cx| view.compare(subject, window, cx))
                        .ok();
                }))
        });
        let rows: Vec<_> = rows.collect();
        let title = if self.details.is_some() {
            div().child(count(files.len(), "changed file"))
        } else {
            working("Reading")
        };
        h_flex()
            .size_full()
            .items_start()
            .border_t_1()
            .border_color(border)
            .child(div().w_1_2().h_full().child(text))
            .child(
                v_flex()
                    .id("commit-files")
                    .w_1_2()
                    .h_full()
                    .overflow_y_scroll()
                    .py_2()
                    .border_l_1()
                    .border_color(border)
                    .child(div().px_3().pb_1().text_xs().text_color(muted).child(title))
                    .children(rows),
            )
    }
}

fn commit_menu(menu: PopupMenu, commit: &Commit, view: &Entity<Workbench>) -> PopupMenu {
    let id = || commit.id.clone();
    let (branch, tag, pick, back, visit, copy) = (id(), id(), id(), id(), id(), id());
    let menu = menu
        .item(entry(
            "New branch from here…",
            IconName::GitBranchPlus,
            view,
            move |this, window, cx| {
                this.new_branch(Some(branch.clone()), window, cx);
            },
        ))
        .item(entry(
            "New tag…",
            IconName::Tag,
            view,
            move |this, window, cx| {
                this.new_tag(tag.clone(), window, cx);
            },
        ))
        .item(entry(
            "Look at this version",
            IconName::Eye,
            view,
            move |this, window, cx| {
                this.switch_branch(Target::Commit(visit.clone()), window, cx);
            },
        ));
    // Git needs to know which side of a merge to use.
    let menu = if commit.parents.len() > 1 {
        menu
    } else {
        menu.item(PopupMenuItem::separator())
            .item(entry(
                "Copy to this branch (cherry-pick)",
                IconName::GitCommitHorizontal,
                view,
                move |this, _, cx| {
                    this.git_do(Action::CherryPick(pick.clone()), cx);
                },
            ))
            .item(entry(
                "Undo with a new commit (revert)",
                IconName::Undo2,
                view,
                move |this, _, cx| {
                    this.git_do(Action::Revert(back.clone()), cx);
                },
            ))
    };
    menu.item(PopupMenuItem::separator()).item(
        PopupMenuItem::new("Copy the number")
            .icon(icon(IconName::Copy))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
            }),
    )
}

/// The name of a branch or tag beside a commit.
fn chip(name: &str, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (symbol, color, short) = if let Some(name) = name.strip_prefix("refs/heads/") {
        (IconName::GitBranch, theme.primary, name)
    } else if let Some(name) = name.strip_prefix("refs/remotes/") {
        (IconName::Cloud, theme.blue, name)
    } else if let Some(name) = name.strip_prefix("refs/tags/") {
        (IconName::Tag, theme.green, name)
    } else {
        (IconName::Archive, theme.muted_foreground, name)
    };
    h_flex()
        .min_w_0()
        .max_w(px(180.))
        .h(px(18.))
        .px(px(6.))
        .gap_1()
        .rounded(px(4.))
        .bg(color.opacity(0.14))
        .text_color(color)
        .text_xs()
        .child(icon(symbol).size(px(11.)))
        .child(div().min_w_0().truncate().child(short.to_owned()))
}

fn lanes(row: graph::Row, head: bool, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let colors = [
        theme.primary,
        theme.blue,
        theme.green,
        theme.chart_2,
        theme.chart_3,
        theme.cyan,
    ];
    let background = theme.background;
    let columns = row.width.min(COLUMNS);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let x = |column: usize| bounds.left() + px((column as f32 + 0.5) * COLUMN);
            let (top, middle, bottom) = (bounds.top(), bounds.center().y, bounds.bottom());
            let place = |end: End| match end {
                End::Top(column) => (point(x(column), top), column),
                End::Commit => (point(x(row.column), middle), row.column),
                End::Bottom(column) => (point(x(column), bottom), column),
            };
            for line in &row.lines {
                let ((from, a), (to, b)) = (place(line.from), place(line.to));
                if a >= columns || b >= columns {
                    continue;
                }
                let mut path = PathBuilder::stroke(px(1.75));
                path.move_to(from);
                if a == b {
                    path.line_to(to);
                } else {
                    let half = (from.y + to.y) / 2.;
                    path.cubic_bezier_to(to, point(from.x, half), point(to.x, half));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, colors[line.color % colors.len()]);
                }
            }
            if row.column < columns {
                let color = colors[row.color % colors.len()];
                let dot = |radius: f32| {
                    let center = point(x(row.column), middle);
                    Bounds::centered_at(center, size(px(radius * 2.), px(radius * 2.)))
                };
                window.paint_quad(fill(dot(4.5), color).corner_radii(px(4.5)));
                // The commit that is checked out is a ring.
                if head {
                    window.paint_quad(fill(dot(2.25), background).corner_radii(px(2.25)));
                }
            }
        },
    )
    .flex_none()
    .h_full()
    .w(px(columns as f32 * COLUMN))
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = v_flex()
            .size_full()
            .child(self.toolbar(cx))
            .child(div().flex_1().min_h_0().child(self.list(cx)));
        let main = match self.selected.clone() {
            None => list.into_any_element(),
            Some(commit) => v_resizable("history-details")
                .child(resizable_panel().child(list))
                .child(
                    resizable_panel()
                        .size(px(220.))
                        .size_range(px(120.)..px(500.))
                        .child(self.detail_view(&commit, cx)),
                )
                .into_any_element(),
        };
        div().size_full().bg(cx.theme().background).child(
            h_resizable("history-layout")
                .child(
                    resizable_panel()
                        .size(px(210.))
                        .size_range(px(140.)..px(400.))
                        .child(self.branch_list(cx)),
                )
                .child(resizable_panel().child(main)),
        )
    }
}
