//! Two versions of a file, in a tab.

use std::path::{Path, PathBuf};

use git::{Commit, Content, File, Kind, Repository, Side, lines, lines::Hunk};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
        button::{Button, ButtonGroup, ButtonVariants as _},
        diff::{
            Diff, DiffChangeIndicator, DiffFile, DiffGutterMarker, DiffHunkSeparator,
            DiffLinePosition, DiffMode, DiffSide, DiffState,
        },
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{Action, Git, Refreshed, file_label, icon};
use crate::{palette::file_name, workbench::Workbench};

/// Below this width, two columns are too narrow for code.
const SPLIT_FROM: Pixels = px(1200.);
/// Lines above a change that a jump to it shows.
const CONTEXT: usize = 2;
/// The name for the component. The real one can have any characters.
const NAME: &str = "file";

/// What is compared. Paths start at the root of the repository.
#[derive(Clone, Debug)]
pub enum Subject {
    /// The last commit with the file as it is now.
    Working(PathBuf),
    /// A commit with the one before it.
    Commit { commit: Commit, file: File },
}

impl Subject {
    pub fn path(&self) -> &Path {
        match self {
            Self::Working(path) => path,
            Self::Commit { file, .. } => &file.path,
        }
    }
}

#[derive(Clone, Debug)]
struct Loaded {
    old: Content,
    new: Content,
    kind: Kind,
    /// The text in the next commit, if parts can be chosen.
    index: Option<String>,
    hunks: Vec<Hunk>,
    /// Which of them the next commit contains.
    chosen: Vec<bool>,
}

pub struct Compare {
    subject: Subject,
    git: Entity<Git>,
    workbench: WeakEntity<Workbench>,
    state: Entity<DiffState>,
    loaded: Option<Loaded>,
    problem: Option<SharedString>,
    current: usize,
    loading: Task<()>,
    _subscription: Subscription,
}

fn text(content: &Content) -> Option<&str> {
    match content {
        Content::Text(text) => Some(text),
        _ => None,
    }
}

/// `old` with the chosen changes.
fn select(old: &str, new: &str, hunks: &[Hunk], chosen: &[bool]) -> String {
    // From the end, so that the earlier places stay right.
    let taken = hunks
        .iter()
        .zip(chosen)
        .rev()
        .filter(|(_, chosen)| **chosen);
    taken.fold(old.to_owned(), |text, (hunk, _)| {
        lines::apply(&text, new, hunk)
    })
}

/// Which changes are in the index, or `None` if it has another text.
fn chosen(old: &str, new: &str, index: &str, hunks: &[Hunk]) -> Option<Vec<bool>> {
    let part = |text: &str, hunk: &Hunk| -> Vec<String> {
        let lines = text
            .split_inclusive('\n')
            .skip(hunk.new.start)
            .take(hunk.new.len());
        lines.map(str::to_owned).collect()
    };
    let staged = lines::changes(old, index);
    let is_staged = |hunk: &Hunk| {
        staged
            .iter()
            .any(|other| other.old == hunk.old && part(index, other) == part(new, hunk))
    };
    let chosen: Vec<bool> = hunks.iter().map(is_staged).collect();
    (select(old, new, hunks, &chosen) == index).then_some(chosen)
}

fn load(
    git: &Repository,
    subject: &Subject,
    change: Option<git::Change>,
    unsaved: Option<String>,
) -> git::Result<Loaded> {
    match subject {
        Subject::Working(path) => {
            let from = change
                .as_ref()
                .and_then(|change| change.from.as_ref())
                .unwrap_or(path);
            let old = git.content(&Side::Commit("HEAD".into()), from)?;
            let new = git.working(path, unsaved, &old)?;
            let mut loaded = Loaded {
                kind: change.as_ref().map_or(Kind::Modified, git::Change::kind),
                index: None,
                hunks: Vec::new(),
                chosen: Vec::new(),
                old,
                new,
            };
            if let (Some(old), Some(new)) = (text(&loaded.old), text(&loaded.new)) {
                loaded.hunks = lines::changes(old, new);
                if let Content::Text(index) = git.content(&Side::Index, path)?
                    && let Some(chosen) = chosen(old, new, &index, &loaded.hunks)
                {
                    (loaded.index, loaded.chosen) = (Some(index), chosen);
                }
            }
            Ok(loaded)
        }
        Subject::Commit { commit, file } => {
            let old = match commit.parents.first() {
                Some(parent) => git.content(
                    &Side::Commit(parent.clone()),
                    file.from.as_ref().unwrap_or(&file.path),
                )?,
                None => Content::Missing,
            };
            let new = git.content(&Side::Commit(commit.id.clone()), &file.path)?;
            let hunks = match (text(&old), text(&new)) {
                (Some(old), Some(new)) => lines::changes(old, new),
                _ => Vec::new(),
            };
            Ok(Loaded {
                old,
                new,
                kind: file.kind,
                index: None,
                hunks,
                chosen: Vec::new(),
            })
        }
    }
}

impl Compare {
    pub fn new(
        subject: Subject,
        unsaved: Option<String>,
        git: Entity<Git>,
        workbench: WeakEntity<Workbench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mode = if window.viewport_size().width >= SPLIT_FROM {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        let state = cx.new(|cx| DiffState::new([], cx).with_mode(mode));
        let subscription = cx.subscribe(&git, |this, _, _: &Refreshed, cx| {
            if let Subject::Working(path) = &this.subject {
                let path = path.clone();
                let view = this.workbench.upgrade();
                let unsaved = view.and_then(|view| view.read(cx).unsaved_text(&path, cx));
                this.load(unsaved, cx);
            }
        });
        let mut this = Self {
            subject,
            git,
            workbench,
            state,
            loaded: None,
            problem: None,
            current: 0,
            loading: Task::ready(()),
            _subscription: subscription,
        };
        this.load(unsaved, cx);
        this
    }

    #[cfg(test)]
    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn title(&self) -> SharedString {
        let name = file_name(self.subject.path());
        match &self.subject {
            Subject::Working(_) => format!("Changes: {name}").into(),
            Subject::Commit { commit, .. } => format!("{name} @ {}", commit.short()).into(),
        }
    }

    #[cfg(test)]
    pub fn hunks(&self) -> Vec<(Hunk, bool)> {
        let loaded = self.loaded.as_ref().unwrap();
        let chosen = loaded
            .chosen
            .iter()
            .copied()
            .chain(std::iter::repeat(false));
        loaded.hunks.iter().cloned().zip(chosen).collect()
    }

    fn load(&mut self, unsaved: Option<String>, cx: &mut Context<Self>) {
        let git = self.git.read(cx);
        let Some(repository) = git.repository().cloned() else {
            return;
        };
        let (subject, change) = (
            self.subject.clone(),
            git.change(self.subject.path()).cloned(),
        );
        let task = cx.background_executor().spawn(async move {
            let loaded = load(&repository, &subject, change, unsaved)?;
            let patch = patch(&loaded);
            Ok::<_, git::Error>((loaded, patch))
        });
        self.loading = cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((loaded, patch)) => this.show(loaded, patch, cx),
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn show(&mut self, loaded: Loaded, patch: Option<String>, cx: &mut Context<Self>) {
        self.problem = None;
        let language = crate::files::language(self.subject.path());
        let files = match patch.map(|patch| DiffFile::parse(&patch)) {
            Some(Ok(files)) => files,
            Some(Err(error)) => {
                self.problem = Some(format!("Cannot show the changes: {}", error.message()).into());
                Vec::new()
            }
            None => Vec::new(),
        };
        let files: Vec<_> = files
            .into_iter()
            .map(|file| file.with_language(language))
            .collect();
        self.state
            .update(cx, |state, cx| state.set_files(files, cx));
        self.current = self.current.min(loaded.hunks.len().saturating_sub(1));
        let first = self.loaded.is_none();
        self.loaded = Some(loaded);
        if first {
            self.go_to(0, cx);
        }
    }

    /// Where a change is on the screen.
    fn position(hunk: &Hunk) -> DiffLinePosition {
        if hunk.new.is_empty() {
            DiffLinePosition::new(NAME, DiffSide::Original, hunk.old.start + 1)
        } else {
            DiffLinePosition::new(NAME, DiffSide::Modified, hunk.new.start + 1)
        }
    }

    /// A click on a changed line chooses the change for the buttons above.
    fn click(&mut self, position: &DiffLinePosition, cx: &mut Context<Self>) {
        let line = position.line() - 1;
        let hit = |hunk: &Hunk| match position.side() {
            DiffSide::Original => hunk.old.contains(&line),
            DiffSide::Modified => hunk.new.contains(&line),
        };
        let hunks = self.loaded.as_ref().map_or(&[][..], |loaded| &loaded.hunks);
        if let Some(index) = hunks.iter().position(hit) {
            self.current = index;
            cx.notify();
        }
    }

    fn go_to(&mut self, index: usize, cx: &mut Context<Self>) {
        let hunk = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.hunks.get(index))
            .cloned();
        if let Some(hunk) = hunk {
            self.current = index;
            // The lines before it show where it is, and the old ones stay in view.
            let line = (hunk.old.start + 1).saturating_sub(CONTEXT);
            let place = DiffLinePosition::new(NAME, DiffSide::Original, line);
            self.state
                .update(cx, |state, cx| state.scroll_to_line(place, cx));
            cx.notify();
        }
    }

    /// Puts one change into the next commit, or takes it out.
    pub fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else { return };
        let (Some(old), Some(new), Some(shown)) =
            (text(&loaded.old), text(&loaded.new), &loaded.index)
        else {
            return;
        };
        let mut chosen = loaded.chosen.clone();
        let Some(one) = chosen.get_mut(index) else {
            return;
        };
        *one = !*one;
        let action = Action::StageText {
            path: self.subject.path().to_owned(),
            shown: shown.clone(),
            text: select(old, new, &loaded.hunks, &chosen),
        };
        self.current = index;
        self.git.update(cx, |git, cx| git.start(action, cx));
    }

    /// Brings back the old lines of one change.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else { return };
        let (Some(old), Some(new)) = (text(&loaded.old), text(&loaded.new)) else {
            return;
        };
        let Some(hunk) = loaded.hunks.get(self.current) else {
            return;
        };
        let undone = lines::undo(old, new, hunk);
        let (path, shown) = (self.subject.path().to_owned(), new.to_owned());
        self.workbench
            .update(cx, |this, cx| {
                this.replace_text(&path, &shown, undone, window, cx)
            })
            .ok();
    }

    fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hunk = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.hunks.get(self.current));
        let line = hunk.map_or(0, |hunk| hunk.new.start);
        let path = self.subject.path().to_owned();
        self.workbench
            .update(cx, |this, cx| {
                this.open_changed_file(&path, line, window, cx)
            })
            .ok();
    }

    // Drawing

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let hunks = self.loaded.as_ref().map_or(0, |loaded| loaded.hunks.len());
        let kind = self
            .loaded
            .as_ref()
            .map_or(Kind::Modified, |loaded| loaded.kind);
        let hunk = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.hunks.get(self.current));
        let line = hunk.map_or(1, |hunk| Self::position(hunk).line());
        let split = self.state.read(cx).mode() == DiffMode::Split;
        let working = matches!(self.subject, Subject::Working(_));
        let (mut added, mut removed) = (0, 0);
        for file in self.state.read(cx).files() {
            (added, removed) = (added + file.additions(), removed + file.deletions());
        }
        let theme = cx.theme();
        let (green, red, muted) = (theme.green, theme.red, theme.muted_foreground);
        let mode = |id: &'static str,
                    symbol,
                    tip: &'static str,
                    mode: DiffMode,
                    on: bool,
                    cx: &mut Context<Self>| {
            Button::new(id)
                .small()
                .icon(icon(symbol))
                .tooltip(tip)
                .selected(on)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.update(cx, |state, cx| state.set_mode(mode, cx));
                    cx.notify();
                }))
        };
        h_flex()
            .h(px(40.))
            .flex_none()
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .text_size(px(13.))
            .child(file_label(self.subject.path(), kind, cx).overflow_hidden())
            .when(added + removed > 0, |row| {
                row.child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(green).child(format!("+{added}")))
                        .child(div().text_color(red).child(format!("−{removed}"))),
                )
            })
            .when(hunks > 0, |row| {
                row.child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("previous-change")
                                .ghost()
                                .small()
                                .icon(icon(IconName::ArrowUp))
                                .tooltip("Previous change")
                                .disabled(self.current == 0)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.go_to(this.current.saturating_sub(1), cx)
                                })),
                        )
                        .child(
                            Button::new("next-change")
                                .ghost()
                                .small()
                                .icon(icon(IconName::ArrowDown))
                                .tooltip("Next change")
                                .disabled(self.current + 1 >= hunks)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.go_to(this.current + 1, cx)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("{} of {hunks}", self.current + 1)),
                        ),
                )
            })
            .when(working && hunks > 0, |row| {
                row.child(
                    Button::new("undo-change")
                        .small()
                        .ghost()
                        .icon(icon(IconName::Undo2))
                        .label(format!("Undo the change in line {line}"))
                        .tooltip("Brings back the old lines. You can undo that in the editor")
                        .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
                )
            })
            .child(
                ButtonGroup::new("compare-mode")
                    .child(mode(
                        "split",
                        IconName::Columns2,
                        "Side by side",
                        DiffMode::Split,
                        split,
                        cx,
                    ))
                    .child(mode(
                        "unified",
                        IconName::Rows2,
                        "Below each other",
                        DiffMode::Unified,
                        !split,
                        cx,
                    )),
            )
            .when(working && kind != Kind::Deleted, |row| {
                row.child(
                    Button::new("open-changed")
                        .small()
                        .ghost()
                        .icon(icon(IconName::Pencil))
                        .tooltip("Edit the file")
                        .on_click(cx.listener(|this, _, window, cx| this.open_file(window, cx))),
                )
            })
    }

    /// What each side is, in words.
    fn sides(&self, cx: &App) -> impl IntoElement + use<> {
        let (old, new): (SharedString, SharedString) = match &self.subject {
            Subject::Working(_) => ("Last commit".into(), "Now".into()),
            Subject::Commit { commit, .. } => (
                "Before".into(),
                format!("{}: {}", commit.short(), commit.subject).into(),
            ),
        };
        let theme = cx.theme();
        let split = self.state.read(cx).mode() == DiffMode::Split;
        let side = |text| div().px_3().min_w_0().truncate().child(text);
        h_flex()
            .h(px(24.))
            .flex_none()
            .text_xs()
            .text_color(theme.muted_foreground)
            .border_b_1()
            .border_color(theme.border)
            .map(|row| {
                if split {
                    row.child(side(old).w_1_2()).child(side(new).w_1_2())
                } else {
                    row.child(side(format!("{old}  →  {new}").into()))
                }
            })
    }

    /// Why no text can be shown.
    fn notice(&self) -> Option<SharedString> {
        if let Some(problem) = &self.problem {
            return Some(problem.clone());
        }
        let loaded = self.loaded.as_ref()?;
        let reason = |content: &Content| match content {
            Content::Binary => Some("This file is not text, so its lines cannot be compared."),
            Content::TooLarge => Some("This file is too large to compare here."),
            Content::Filtered => Some(
                "Git stores this file in another form, such as with Git LFS, so it is not compared.",
            ),
            Content::Missing | Content::Text(_) => None,
        };
        if let Some(reason) = reason(&loaded.old).or(reason(&loaded.new)) {
            return Some(reason.into());
        }
        if loaded.old == loaded.new {
            return Some("The text is the same as in the last commit.".into());
        }
        // An empty new or deleted file has no lines to show.
        let empty = |content| text(content).unwrap_or_default().is_empty();
        (empty(&loaded.old) && empty(&loaded.new)).then(|| "This file is empty.".into())
    }
}

/// The complete texts for the component. `None` if there is nothing to show.
fn patch(loaded: &Loaded) -> Option<String> {
    let known = |content: &Content| matches!(content, Content::Text(_) | Content::Missing);
    let (old, new) = (text(&loaded.old), text(&loaded.new));
    let differs = known(&loaded.old)
        && known(&loaded.new)
        && old.unwrap_or_default() != new.unwrap_or_default();
    differs.then(|| lines::patch(NAME, old, new))
}

impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.header(cx));
        if let Some(notice) = self.notice() {
            return page.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(icon(IconName::FileText).size(px(28.)))
                    .child(notice),
            );
        }
        let Some(loaded) = &self.loaded else {
            return page;
        };
        let choosable = loaded.index.is_some();
        let markers = loaded.chosen.iter().enumerate().map(|(index, chosen)| {
            let label = if *chosen {
                "Take this change out of the commit"
            } else {
                "Put this change into the commit"
            };
            DiffGutterMarker::new(("hunk", index), Self::position(&loaded.hunks[index]))
                .with_label(label)
        });
        let markers: Vec<_> = markers.collect();
        let chosen = loaded.chosen.clone();
        let mixed = !choosable && matches!(self.subject, Subject::Working(_)) && self.is_staged(cx);
        let view = cx.entity();
        let clicked = cx.entity();
        let size = crate::preferences::get(cx).editor.font_size;
        page.child(self.sides(cx))
            .when(mixed, |page| page.child(self.older_version(cx)))
            .child(
                div().flex_1().min_h_0().child(
                    Diff::new(&self.state)
                        .header_visible(false)
                        .hunk_separator(DiffHunkSeparator::Simple)
                        .change_indicator(DiffChangeIndicator::Bars)
                        .text_size(px(size as f32))
                        .size_full()
                        .on_line_click(move |position, _, _, cx| {
                            clicked.update(cx, |this, cx| this.click(position, cx));
                        })
                        .when(choosable, |diff| {
                            diff.gutter_markers(markers).render_gutter_marker(
                                move |marker, _, cx| {
                                    let index = match marker.id() {
                                        ElementId::NamedInteger(_, index) => *index as usize,
                                        _ => 0,
                                    };
                                    let on = chosen.get(index).copied().unwrap_or(false);
                                    let symbol = if on {
                                        IconName::SquareCheck
                                    } else {
                                        IconName::Square
                                    };
                                    let color = if on {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().muted_foreground
                                    };
                                    let view = view.clone();
                                    Button::new(("choose-hunk", index))
                                        .ghost()
                                        .xsmall()
                                        .icon(icon(symbol).text_color(color))
                                        .tooltip(marker.label().clone())
                                        .on_click(move |_, _, cx| {
                                            view.update(cx, |this, cx| this.toggle(index, cx));
                                        })
                                },
                            )
                        }),
                ),
            )
    }
}

impl Compare {
    fn is_staged(&self, cx: &App) -> bool {
        let change = self.git.read(cx).change(self.subject.path());
        change.is_some_and(|change| change.staged.is_some() && change.unstaged.is_some())
    }

    /// The commit has a text that is neither the old nor the present one.
    fn older_version(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .px_3()
            .py_1()
            .gap_3()
            .text_xs()
            .bg(theme.warning.opacity(0.1))
            .child(icon(IconName::Info).xsmall().text_color(theme.warning))
            .child(
                div()
                    .flex_1()
                    .child("You changed this file again after choosing it for the commit."),
            )
            .child(
                Button::new("choose-now")
                    .xsmall()
                    .label("Take the present version")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let action = Action::Stage(vec![this.subject.path().to_owned()]);
                        this.git.update(cx, |git, cx| git.start(action, cx));
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use git::lines;

    use super::{chosen, select};

    #[test]
    fn knows_which_changes_are_in_the_next_commit() {
        let old = "a\nb\nc\nd\ne\n";
        let new = "A\nb\nc\nD\nD2\ne\nf\n";
        let hunks = lines::changes(old, new);
        assert_eq!(hunks.len(), 3);
        for choice in [
            [false, false, false],
            [true, false, true],
            [false, true, false],
            [true; 3],
        ] {
            let index = select(old, new, &hunks, &choice);
            assert_eq!(
                chosen(old, new, &index, &hunks).as_deref(),
                Some(&choice[..])
            );
        }
        assert_eq!(select(old, new, &hunks, &[true; 3]), new);
        assert_eq!(chosen(old, new, "something else\n", &hunks), None);
    }
}
