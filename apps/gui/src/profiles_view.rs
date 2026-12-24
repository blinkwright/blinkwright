//! The builds of a Zephyr project that lie side by side: which one is used,
//! new ones for another board or with other options, and their end.

use api::{
    AddBuildProfile, BoardEntry, BuildProfile, ListBoards, ListBuildProfiles, ProfileKind,
    RemoveBuildProfile, SelectBuildProfile,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::profiles::STANDARD;

use crate::{
    debug::Session,
    preferences::controls::{choice, muted, option, text_field},
    question::{Question, Tone, notice},
    workbench::Workbench,
};

const MOST_BOARDS: usize = 6;
/// Shorter words are part of too many boards.
const SHORTEST_SEARCH: usize = 2;
const KINDS: [ProfileKind; 3] = [ProfileKind::Release, ProfileKind::Debug, ProfileKind::Same];

struct Form {
    kind: ProfileKind,
    name: Entity<InputState>,
    /// What the form wrote itself. It may change it again.
    suggested: String,
    search: Entity<InputState>,
    /// Empty: that of the project.
    board: String,
}

pub(crate) struct ProfilesView {
    workbench: WeakEntity<Workbench>,
    session: Entity<Session>,
    profiles: Option<Vec<BuildProfile>>,
    boards: Vec<BoardEntry>,
    form: Option<Form>,
    problem: Option<String>,
    waits: bool,
}

pub(crate) fn open(
    workbench: &Entity<Workbench>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ProfilesView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    let view = cx.new(|cx| {
        let mut view = ProfilesView {
            workbench,
            session,
            profiles: None,
            boards: Vec::new(),
            form: None,
            problem: None,
            waits: false,
        };
        view.load(cx);
        view
    });
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let view = content.clone();
        dialog
            .w(px(720.))
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| view.update(cx, ProfilesView::back))
            .child(content.clone())
    });
    view
}

/// Builds this profile from now on, and shows its files.
pub(crate) fn choose(
    workbench: &Entity<Workbench>,
    name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let session = workbench.read(cx).session.clone();
    let handle = window.window_handle();
    let request = SelectBuildProfile {
        name: name.clone(),
        program: String::new(),
    };
    let answer = move |this: &mut Workbench,
                       result: Result<(), api::Failure>,
                       cx: &mut Context<Workbench>| {
        let view = cx.entity();
        // The names of the title bar come from the file.
        this.project.update(cx, |file, cx| file.reload(cx));
        cx.defer(move |cx| {
            let done = handle.update(cx, |_, window, cx| match result {
                Ok(()) => view.update(cx, |this, cx| this.refresh(window, cx)),
                Err(failure) => {
                    window.push_notification(Notification::error(failure.message), cx);
                }
            });
            done.ok();
        });
    };
    workbench.update(cx, |_, cx| {
        crate::debug::ask(&session, request, answer, cx);
    });
}

/// All profiles for the menu of the title bar.
pub(crate) fn menu(menu: PopupMenu, workbench: &Entity<Workbench>, cx: &App) -> PopupMenu {
    let project = workbench.read(cx).project.read(cx).get();
    let chosen = project.profile().map_or(STANDARD, |one| &one.name);
    let own = project.profiles.iter().map(|one| one.name.as_str());
    let mut menu = menu.min_w(px(220.));
    for name in [STANDARD].into_iter().chain(own) {
        let (view, name) = (workbench.clone(), name.to_owned());
        let item = PopupMenuItem::new(title(&name)).checked(name == chosen);
        menu = menu.item(item.on_click(move |_, window, cx| {
            let (view, name) = (view.clone(), name.clone());
            // After the menu has given the focus back.
            window.defer(cx, move |window, cx| choose(&view, name, window, cx));
        }));
    }
    menu.separator()
        .menu("Build Profiles…", Box::new(crate::ShowProfiles))
        .menu("Project Settings…", Box::new(crate::OpenProjectSettings))
}

/// The standard build is no name that the user gave.
fn title(name: &str) -> String {
    match name {
        STANDARD => "Standard".into(),
        name => name.into(),
    }
}

fn about_kind(kind: ProfileKind) -> (&'static str, &'static str) {
    match kind {
        ProfileKind::Release => (
            "Release",
            "Small and fast, without checks. For devices that you give away.",
        ),
        ProfileKind::Debug => ("Debug", "Easy to follow step by step, with checks."),
        ProfileKind::Same => ("As now", "The options of the project."),
    }
}

/// A name that says what is different.
fn suggest(kind: ProfileKind, board: &str) -> String {
    let board = board.split(['/', '@']).next().unwrap_or_default();
    let kind = match kind {
        ProfileKind::Release => "release",
        ProfileKind::Debug => "debug",
        ProfileKind::Same if board.is_empty() => "second",
        ProfileKind::Same => return board.to_owned(),
    };
    match board {
        "" => kind.into(),
        board => format!("{board}-{kind}"),
    }
}

fn matching<'a>(boards: &'a [BoardEntry], search: &str) -> Vec<&'a BoardEntry> {
    let search = search.trim().to_lowercase();
    if search.len() < SHORTEST_SEARCH {
        return Vec::new();
    }
    let words: Vec<_> = search.split_whitespace().collect();
    let fits = |board: &&BoardEntry| {
        let text = format!("{} {}", board.id, board.name).to_lowercase();
        words.iter().all(|word| text.contains(word))
    };
    let mut found: Vec<_> = boards.iter().filter(fits).collect();
    // The usual ones have short names.
    found.sort_by_key(|board| (!board.id.starts_with(&search), board.id.len()));
    found.truncate(MOST_BOARDS);
    found
}

impl ProfilesView {
    fn load(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<Vec<BuildProfile>, api::Failure>,
                      cx: &mut Context<Self>| {
            this.waits = false;
            match result {
                Ok(profiles) => this.profiles = Some(profiles),
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        self.waits = true;
        crate::debug::ask(&self.session.clone(), ListBuildProfiles {}, answer, cx);
        cx.notify();
    }

    /// Whether the dialog may close.
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        cx.notify();
        self.form.take().is_none()
    }

    pub(crate) fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.boards.is_empty() {
            let answer = |this: &mut Self,
                          result: Result<Vec<BoardEntry>, api::Failure>,
                          cx: &mut Context<Self>| {
                // Without them, a name can still be typed.
                this.boards = result.unwrap_or_default();
                cx.notify();
            };
            crate::debug::ask(&self.session.clone(), ListBoards {}, answer, cx);
        }
        let kind = ProfileKind::Release;
        let suggested = suggest(kind, "");
        let input =
            |value: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                let value = value.to_owned();
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(value)
                })
            };
        let name = input(&suggested, "release", window, cx);
        let search = input("", "Search, like nrf52840dk", window, cx);
        for one in [&name, &search] {
            cx.subscribe(one, |this, _, event, cx| {
                if let InputEvent::Change = event {
                    this.problem = None;
                    cx.notify();
                }
            })
            .detach();
        }
        self.problem = None;
        self.form = Some(Form {
            kind,
            name,
            suggested,
            search,
            board: String::new(),
        });
        cx.notify();
    }

    /// Changes the form, and the name with it if the user has not typed one.
    pub(crate) fn set(
        &mut self,
        kind: Option<ProfileKind>,
        board: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.form else { return };
        form.kind = kind.unwrap_or(form.kind);
        if let Some(board) = board {
            form.board = board;
            form.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if form.name.read(cx).value() == form.suggested.as_str() {
            form.suggested = suggest(form.kind, &form.board);
            let text = form.suggested.clone();
            form.name
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        cx.notify();
    }

    pub(crate) fn add(&mut self, uses: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        if self.waits {
            return;
        }
        let typed = form.search.read(cx).value().trim().to_owned();
        if !typed.is_empty() {
            self.problem = Some("Choose the board from the list, or empty the search.".into());
            cx.notify();
            return;
        }
        let name = form.name.read(cx).value().trim().to_owned();
        let request = AddBuildProfile {
            name: name.clone(),
            board: form.board.clone(),
            kind: form.kind,
        };
        let handle = window.window_handle();
        self.waits = true;
        let answer =
            move |this: &mut Self, result: Result<(), api::Failure>, cx: &mut Context<Self>| {
                this.waits = false;
                match result {
                    Ok(()) => {
                        this.form = None;
                        this.load(cx);
                        let view = cx.entity();
                        cx.defer(move |cx| {
                            let done = handle.update(cx, |_, window, cx| {
                                view.update(cx, |this, cx| {
                                    this.follow(uses.then_some(name), window, cx)
                                });
                            });
                            done.ok();
                        });
                    }
                    Err(failure) => this.problem = Some(failure.message),
                }
                cx.notify();
            };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    /// The window shows the files as they are now, and builds this profile.
    fn follow(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let Some(name) = name else {
            workbench.update(cx, |this, cx| this.refresh(window, cx));
            return;
        };
        let handle = window.window_handle();
        let request = SelectBuildProfile {
            name,
            program: String::new(),
        };
        let answer =
            move |this: &mut Self, result: Result<(), api::Failure>, cx: &mut Context<Self>| {
                this.problem = result.err().map(|failure| failure.message);
                this.load(cx);
                cx.defer(move |cx| {
                    let done = handle.update(cx, |_, window, cx| {
                        workbench.update(cx, |this, cx| this.refresh(window, cx));
                    });
                    done.ok();
                });
            };
        self.problem = None;
        crate::debug::ask(&self.session.clone(), request, answer, cx);
    }

    fn ask_remove(&self, profile: &BuildProfile, window: &mut Window, cx: &mut Context<Self>) {
        let (view, name) = (cx.entity(), profile.name.clone());
        let folder = profile.binary_dir.clone().unwrap_or_default();
        let remove = move |window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.remove(name.clone(), window, cx));
        };
        let question = Question::new(format!("Remove the profile {}?", profile.name))
            .lead("Your program and the other builds stay as they are.")
            .note(
                Tone::Danger,
                format!("The folder {folder} is deleted"),
                "It only has what the build made.",
            )
            .note(
                Tone::Info,
                "Files that you changed stay",
                profile.files.join(", "),
            );
        question.ask(vec![("Remove", Box::new(remove))], window, cx);
    }

    fn remove(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer = move |this: &mut Self,
                           result: Result<Vec<String>, api::Failure>,
                           cx: &mut Context<Self>| {
            this.problem = result.err().map(|failure| failure.message);
            this.load(cx);
            let view = cx.entity();
            cx.defer(move |cx| {
                let done = handle.update(cx, |_, window, cx| {
                    view.update(cx, |this, cx| this.follow(None, window, cx));
                });
                done.ok();
            });
        };
        self.waits = true;
        crate::debug::ask(
            &self.session.clone(),
            RemoveBuildProfile { name },
            answer,
            cx,
        );
        cx.notify();
    }

    fn line(&self, index: usize, profile: &BuildProfile, cx: &mut Context<Self>) -> Div {
        let state = match profile.suggested_program {
            Some(_) => "built",
            None => "not built yet",
        };
        let mut about = vec![profile.board.clone(), state.into()];
        about.extend(profile.files.iter().cloned());
        about.retain(|text| !text.is_empty());
        let (view, name) = (cx.entity(), profile.name.clone());
        let choose = option(
            ("profile", index),
            title(&profile.name),
            Some(about.join(" · ").into()),
            profile.is_chosen,
            move |window, cx| {
                view.update(cx, |this, cx| this.follow(Some(name.clone()), window, cx));
            },
            cx,
        );
        let own = profile.clone();
        let remove = Button::new(("remove-profile", index))
            .small()
            .ghost()
            .label("Remove…")
            .disabled(self.waits)
            .on_click(cx.listener(move |this, _, window, cx| this.ask_remove(&own, window, cx)));
        h_flex()
            .flex_none()
            .gap_2()
            .child(choose.flex_1().min_w_0())
            .when(profile.name != STANDARD, |line| line.child(remove))
    }

    fn list(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let profiles = self.profiles.clone().unwrap_or_default();
        let lines = profiles.iter().enumerate();
        let lines: Vec<_> = lines
            .map(|(index, profile)| self.line(index, profile, cx))
            .collect();
        v_flex()
            .id("profiles")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_1()
            .when(self.profiles.is_none() && self.problem.is_none(), |page| {
                page.child(muted("Reading the profiles…", cx))
            })
            .children(lines)
    }

    fn form(&self, form: &Form, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = KINDS.iter().position(|kind| *kind == form.kind);
        let view = cx.entity();
        let kinds = choice(
            "profile-kind",
            KINDS.map(|kind| about_kind(kind).0),
            selected.unwrap_or_default(),
            move |index, window, cx| {
                view.update(cx, |this, cx| {
                    this.set(Some(KINDS[index]), None, window, cx)
                });
            },
        );
        let search = form.search.read(cx).value();
        let found: Vec<_> = matching(&self.boards, &search)
            .into_iter()
            .enumerate()
            .map(|(index, board)| {
                let (view, id) = (cx.entity(), board.id.clone());
                option(
                    ("profile-board", index),
                    board.id.clone(),
                    Some(board.name.clone().into()),
                    board.id == form.board,
                    move |window, cx| {
                        view.update(cx, |this, cx| this.set(None, Some(id.clone()), window, cx));
                    },
                    cx,
                )
            })
            .collect();
        // One that no list has can still be right.
        let is_unknown = found.is_empty() && search.trim().len() >= SHORTEST_SEARCH;
        let own = is_unknown.then(|| {
            let (view, id) = (cx.entity(), search.trim().to_owned());
            option(
                "own-board",
                format!("Use {id}"),
                Some("Not in the list of this version of Zephyr".into()),
                false,
                move |window, cx| {
                    view.update(cx, |this, cx| this.set(None, Some(id.clone()), window, cx));
                },
                cx,
            )
        });
        let is_own = form.board.is_empty();
        let board = match is_own {
            true => "That of the project".to_owned(),
            false => form.board.clone(),
        };
        let back = Button::new("board-of-project")
            .small()
            .ghost()
            .label("Take that of the project")
            .on_click(cx.listener(|this, _, window, cx| {
                this.set(None, Some(String::new()), window, cx);
            }));
        let label = |text: &'static str| div().text_sm().child(text);
        v_flex()
            .id("profile-form")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_5()
            .child(
                v_flex()
                    .flex_none()
                    .gap_2()
                    .child(label("Options"))
                    .child(h_flex().child(kinds))
                    .child(muted(about_kind(form.kind).1, cx)),
            )
            .child(
                v_flex()
                    .flex_none()
                    .gap_2()
                    .child(label("Board"))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(board),
                            )
                            .when(!is_own, |line| line.child(back)),
                    )
                    // Room for the frame of the field.
                    .child(div().px_1().child(Input::new(&form.search).small()))
                    .children(found)
                    .children(own),
            )
            .child(
                text_field(
                    "Name",
                    "Its folder is called build-… after it. Letters, digits, - and _.",
                    &form.name,
                    cx,
                )
                .flex_none(),
            )
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let bar = h_flex()
            .flex_none()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_3()
            .gap_2();
        if self.form.is_some() {
            return bar
                .child(
                    Button::new("profiles-back")
                        .label("← Back")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.back(cx);
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("add-profile")
                        .label("Add")
                        .disabled(self.waits)
                        .on_click(cx.listener(|this, _, window, cx| this.add(false, window, cx))),
                )
                .child(
                    Button::new("add-and-use")
                        .primary()
                        .label("Add and use it")
                        .disabled(self.waits)
                        .on_click(cx.listener(|this, _, window, cx| this.add(true, window, cx))),
                );
        }
        bar.child(
            Button::new("new-profile")
                .label("Add a profile…")
                .disabled(self.profiles.is_none())
                .on_click(cx.listener(|this, _, window, cx| this.begin(window, cx))),
        )
        .child(div().flex_1())
        .child(
            Button::new("close-profiles")
                .label("Close")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
    }
}

impl Render for ProfilesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, hint) = match &self.form {
            Some(_) => (
                "A new build profile",
                "It has a folder and a file for options of its own.",
            ),
            None => (
                "Build profiles",
                "Builds side by side, for other boards or options. Click the one to use.",
            ),
        };
        let body = match &self.form {
            Some(form) => self.form(form, cx),
            None => self.list(cx),
        };
        v_flex()
            .h(px(560.))
            .p_5()
            .gap_4()
            .child(
                v_flex()
                    .flex_none()
                    .gap_1()
                    .child(div().text_lg().font_weight(FontWeight::MEDIUM).child(title))
                    .child(muted(hint, cx)),
            )
            .child(body)
            .children(
                self.problem
                    .iter()
                    .map(|text| notice(Tone::Danger, text.clone(), cx).flex_none()),
            )
            .child(self.footer(cx))
    }
}

#[cfg(test)]
mod tests {
    use api::{BoardEntry, ProfileKind};

    use super::{matching, suggest};

    #[test]
    fn suggests_a_name_that_says_what_differs() {
        assert_eq!(suggest(ProfileKind::Release, ""), "release");
        let board = "nrf5340dk@2.0.0/nrf5340/cpuapp";
        assert_eq!(suggest(ProfileKind::Same, board), "nrf5340dk");
        assert_eq!(suggest(ProfileKind::Debug, board), "nrf5340dk-debug");
    }

    #[test]
    fn finds_boards_by_id_and_name() {
        let board = |id: &str, name: &str| BoardEntry {
            id: id.into(),
            name: name.into(),
            manufacturer: String::new(),
            family: String::new(),
        };
        let boards = [
            board("other_nrf52840dk", "Copy"),
            board("nrf52840dk/nrf52811", "nRF52840 DK"),
            board("nrf52840dk/nrf52840", "nRF52840 DK"),
            board("nucleo_f401re", "Nucleo F401RE"),
        ];
        let ids = |search: &str| -> Vec<_> {
            matching(&boards, search)
                .iter()
                .map(|one| one.id.clone())
                .collect()
        };
        assert_eq!(ids("n"), [""; 0]);
        assert_eq!(ids("Nucleo re"), ["nucleo_f401re"]);
        assert_eq!(ids("nrf52840dk")[0], "nrf52840dk/nrf52811");
        assert_eq!(ids("nrf52840dk").len(), 3);
    }
}
