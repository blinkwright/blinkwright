//! Main window: the open project, its files and the debug session.
//!
//! This file holds the state and what the commands do. `layout` draws it.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use api::{State, StepKind};
use gpui_kit::{
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogId,
        input::{InputEditsEvent, InputEvent, Position, Rope, RopeExt as _, ShowDocumentHandler},
        menu::AppMenuBar,
        notification::Notification,
        tree::{TreeItem, TreeState},
    },
    *,
};
use language::{
    lsp_types::{ShowDocumentParams, TextEdit, WorkspaceEdit},
    uri_to_path,
};
use settings::History;

use crate::{
    COMMANDS, MISRA_COMMANDS, OpenFolder,
    analysis::Analysis,
    assistant::{Assistant, Caller, ProblemsChanged},
    breakpoints::Breakpoints,
    built, config_view,
    debug::{
        BottomPanel, Folded, Inspector, SerialView, Session, SessionEvent, ShowLine, Tab, rules,
    },
    desk::{Desk, OpenFile},
    devices_view, dialogs,
    document::{Committed, Document},
    export_view,
    files::{self, Entry},
    git::{
        Action, Asked, Compare, Conflict, Failure, Finished, Git, GitPanel, History as GitHistory,
        NeedsApproval, Refreshed, count,
    },
    line_edits::LineCommand,
    names::{self, Symbol},
    pages::{Details, shows_details},
    palette::{self, Chosen, Content, file_name},
    partitions_view,
    places::{Place, Places},
    plan_view,
    preferences::{self, GuideCallbacks, Page, Preferences},
    problems, profiles_view,
    project_file::{ProjectFile, ProjectProblem},
    question::{Answer, Question, Tone, error_note},
    search::{self, OpenHit, ReplaceHits, SearchPanel},
    shell::ShellView,
    size_view, updating, windows,
};

/// How long the pointer stands still before a problem covers the text.
const POINTER_RESTS: Duration = Duration::from_millis(600);
const SEND_AFTER: Duration = Duration::from_millis(150);
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// How often to look whether a terminal has changed the repository.
const LOOK_EVERY: Duration = Duration::from_secs(2);
const REMEMBER_AFTER: Duration = Duration::from_secs(1);
/// Files opened with a new project, if they exist.
const FIRST_FILES: [&str; 5] = [
    "src/main.c",
    "Src/main.c",
    "main/main.c",
    "Core/Src/main.c",
    "main.c",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Edit,
    Debug,
}

/// What the left panel shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Files,
    Search,
    Git,
}

/// A tab that is not a file.
#[derive(Clone)]
pub enum Sheet {
    Compare(Entity<Compare>),
    Conflict(Entity<Conflict>),
    History(Entity<GitHistory>),
}

impl Sheet {
    pub fn title(&self, cx: &App) -> SharedString {
        match self {
            Self::Compare(view) => view.read(cx).title(),
            Self::Conflict(view) => view.read(cx).title(),
            Self::History(view) => view.read(cx).title(),
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Self::Compare(view) => view.clone().into(),
            Self::Conflict(view) => view.clone().into(),
            Self::History(view) => view.clone().into(),
        }
    }
}

/// What is open below the editor while editing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lower {
    Closed,
    Problems,
    Output,
    Serial,
    Terminal,
}

/// The last commit of a file, or `None` if its lines cannot be compared.
fn committed(git: &git::Repository, path: &Path, text: &str) -> Option<Committed> {
    let old = git.content(&git::Side::Commit("HEAD".into()), path).ok()?;
    let new = git.working(path, Some(text.to_owned()), &old).ok()?;
    let (git::Content::Text(old), git::Content::Text(new)) = (old, new) else {
        return None;
    };
    Some(Committed {
        text: old.into(),
        converts: new.len() != text.len(),
    })
}

/// A file with its new text, which has passed all checks.
struct FileChange {
    path: PathBuf,
    /// Of the document, if it is open.
    index: Option<usize>,
    edits: Vec<TextEdit>,
    new: String,
}

pub struct Workbench {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) history: History,
    pub(crate) history_path: Option<PathBuf>,
    /// Writes down what is open, a moment after the last change.
    remembering: Task<()>,
    pub(crate) files: Entity<TreeState>,
    tree_items: Vec<TreeItem>,
    pub(crate) all_files: Rc<Vec<PathBuf>>,
    /// The last one was closed last.
    pub(crate) closed: Vec<PathBuf>,
    scan: Task<()>,
    pub(crate) documents: Vec<Document>,
    pub(crate) active: usize,
    /// The other file on screen, by its editor. All commands mean `active`, so
    /// a click on this one makes both change their roles, not their places.
    beside: Option<EntityId>,
    /// `active` is the right one of both.
    pub(crate) right: bool,
    /// Tabs after those of the files, with one of each kind.
    pub(crate) sheets: Vec<Sheet>,
    /// The one in front, or `None` while a file is.
    pub(crate) sheet: Option<usize>,
    pub(crate) places: Places,
    pub(crate) mode: Mode,
    pub(crate) side: Side,
    pub(crate) lower: Lower,
    pub(crate) project: Entity<ProjectFile>,
    pub(crate) assistant: Entity<Assistant>,
    /// The names in the file in front, as clangd last told them.
    outline: Option<Outline>,
    pub(crate) search: Entity<SearchPanel>,
    pub(crate) git: Entity<Git>,
    pub(crate) git_panel: Entity<GitPanel>,
    pub(crate) breakpoints: Entity<Breakpoints>,
    pub(crate) session: Entity<Session>,
    pub(crate) inspector: Entity<Inspector>,
    pub(crate) bottom: Entity<BottomPanel>,
    pub(crate) serial: Entity<SerialView>,
    pub(crate) shell: Entity<ShellView>,
    pub(crate) focus: FocusHandle,
    /// Of the last build that worked.
    pub(crate) size: Option<size_view::Sizes>,
    /// Tests go on while their page is closed.
    pub(crate) tests: Option<Entity<crate::tests_view::TestsView>>,
    pub(crate) device: Option<Entity<crate::device_view::DeviceView>>,
    pub(crate) analysis: Analysis,
    /// macOS shows the menus at the top of the screen.
    pub(crate) menu_bar: Option<Entity<AppMenuBar>>,
    /// What the system shows for this window, such as in the list of windows.
    pub(crate) window_title: String,
    /// The user has decided about the unsaved files.
    may_close: bool,
    /// What the menus show now.
    pub(crate) menus_have_misra: bool,
    /// CubeMX works on the files.
    pub(crate) generating: bool,
    /// The dialog with a question of Git.
    pub(crate) git_question: Option<DialogId>,
    _subscriptions: Vec<Subscription>,
}

/// The window shows the menus itself where the system does not.
fn shows_menu_bar() -> bool {
    // For a look at it on a Mac.
    #[cfg(feature = "measure")]
    if std::env::var_os("BLINKWRIGHT_MENU_BAR").is_some() {
        return true;
    }
    !cfg!(target_os = "macos")
}

/// The folder that opens. In a project of STM32CubeMX2, it is the one inside
/// that was made for CMake.
pub(crate) fn real_folder(folder: &Path) -> PathBuf {
    let folder = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    project::cubemx2::export(&folder).unwrap_or(folder)
}

/// The names in a file. A new question replaces, and so cancels, the last one.
struct Outline {
    path: PathBuf,
    symbols: Vec<Symbol>,
    _asked: Task<()>,
}

/// Marks the message about programs that are not installed.
struct MissingNeeds;

impl Workbench {
    /// `history_path` is where the recent folders are kept, if anywhere.
    pub fn new(
        folder: Option<PathBuf>,
        history_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let breakpoints = cx.new(|_| Breakpoints::default());
        let project = cx.new(|_| ProjectFile::default());
        let session = cx.new(|cx| Session::new(project.clone(), breakpoints.clone(), cx));
        let assistant = cx.new(|cx| {
            let mut assistant = Assistant::new();
            assistant.ask_engine(&session, cx);
            assistant
        });
        let search = cx.new(|cx| SearchPanel::new(assistant.clone(), window, cx));
        let serial = cx.new(|cx| SerialView::new(session.clone(), window, cx));
        let shell = cx.new(ShellView::new);
        let inspector = cx.new(|cx| Inspector::new(session.clone(), window, cx));
        let approvals = history_path
            .as_ref()
            .map(|path| path.with_file_name("repositories.toml"));
        let git = cx.new(|_| Git::new(approvals));
        let view = cx.entity().downgrade();
        let git_panel = cx.new(|cx| GitPanel::new(git.clone(), view, window, cx));
        let mut subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&session, window, |this, _, event, window, cx| {
                this.session_event(event, window, cx);
            }),
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe(&git, |this, _, _: &Refreshed, cx| {
                this.compare_all(true, cx)
            }),
            cx.subscribe_in(&git, window, |this, _, event: &Finished, window, cx| {
                this.git_finished(event, window, cx);
            }),
            cx.subscribe_in(&git, window, |this, _, asked: &Asked, window, cx| {
                this.git_asked(asked, window, cx);
            }),
            cx.subscribe_in(&git, window, |this, _, event: &Failure, window, cx| {
                this.git_failed(event, window, cx);
            }),
            cx.subscribe_in(
                &git,
                window,
                |this, _, event: &NeedsApproval, window, cx| {
                    this.git_approval(event, window, cx);
                },
            ),
            cx.observe(&project, |this: &mut Self, _, cx| {
                if this.menus_have_misra != this.wants_misra(cx) {
                    this.show_menus(cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(
                &project,
                window,
                |_, _, ProjectProblem(problem), window, cx| {
                    window.push_notification(error_note(problem.clone()), cx);
                },
            ),
            cx.observe(&breakpoints, |this, _, cx| {
                for document in &this.documents {
                    document.repaint(cx);
                }
                this.remember_later(cx);
                cx.notify();
            }),
            cx.observe(&assistant, |this, _, cx| {
                this.follow_names(false, cx);
                cx.notify();
            }),
            // Another file can come to the front in many ways.
            cx.observe_self(|this, cx| this.follow_names(false, cx)),
            cx.subscribe(&assistant, |this, _, ProblemsChanged(path), cx| {
                this.update_problems(path, cx);
            }),
            cx.subscribe_in(&search, window, |this, _, hit: &OpenHit, window, cx| {
                this.open_at(hit.path.clone(), hit.start, hit.length, window, cx);
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, hits: &ReplaceHits, window, cx| {
                    this.ask_to_replace(hits, window, cx);
                },
            ),
            cx.subscribe_in(
                &inspector,
                window,
                |this, _, line: &ShowLine, window, cx| {
                    let start = Position::new(line.row as u32, 0);
                    this.open_at(line.path.clone(), start, 0, window, cx);
                },
            ),
            cx.subscribe(&inspector, |this, inspector, _: &Folded, cx| {
                let folded = inspector.read(cx).folded.clone();
                this.change_history(|history| history.folded_sections = folded);
            }),
            cx.observe_global_in::<Preferences>(window, Self::settings_changed),
            cx.observe_global::<crate::pages::Opened>(|this, cx| {
                this.hide_help(cx);
            }),
            cx.observe_global::<Details>(|this, cx| {
                let shown = shows_details(cx);
                this.change_history(|history| history.show_details = shown);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    // Another window can have changed them, also one of another
                    // Blinkwright. There is only one menu bar on macOS.
                    preferences::read_again(window, cx);
                    this.read_history();
                    this.show_menus(cx);
                    this.refresh(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                preferences::apply_theme(window, cx);
            }),
        ];
        let bottom = cx
            .new(|cx| BottomPanel::new(session.clone(), serial.clone(), shell.clone(), window, cx));
        subscriptions.push(cx.subscribe_in(
            &bottom,
            window,
            |this, _, line: &ShowLine, window, cx| {
                if let Some(path) = this.find_source(&line.path) {
                    let start = Position::new(line.row as u32, 0);
                    this.open_at(path, start, 0, window, cx);
                }
            },
        ));
        Self::follow_repository(window, cx);
        let mut this = Self {
            folder: None,
            history: history_path
                .as_deref()
                .map(History::load)
                .unwrap_or_default(),
            history_path,
            remembering: Task::ready(()),
            files: cx.new(|cx| TreeState::new(cx)),
            tree_items: Vec::new(),
            all_files: Rc::default(),
            closed: Vec::new(),
            scan: Task::ready(()),
            documents: Vec::new(),
            active: 0,
            beside: None,
            right: false,
            sheets: Vec::new(),
            sheet: None,
            places: Places::default(),
            mode: Mode::Edit,
            side: Side::Files,
            lower: Lower::Closed,
            project,
            assistant,
            outline: None,
            search,
            git,
            git_panel,
            bottom,
            serial,
            shell,
            breakpoints,
            session,
            inspector,
            focus: cx.focus_handle(),
            menu_bar: shows_menu_bar().then(|| AppMenuBar::new(cx)),
            window_title: String::new(),
            size: None,
            tests: None,
            device: None,
            analysis: Analysis::default(),
            may_close: false,
            generating: false,
            menus_have_misra: false,
            git_question: None,
            _subscriptions: subscriptions,
        };
        cx.set_global(Details(this.history.show_details));
        let folded = this.history.folded_sections.clone();
        this.inspector
            .update(cx, |inspector, _| inspector.folded = folded);
        this.focus.focus(window, cx);
        if let Some(problem) = cx.global_mut::<Preferences>().problem.take() {
            // The notification layer exists only after the window is complete.
            window.defer(cx, move |window, cx| {
                window.push_notification(Notification::warning(problem).autohide(false), cx);
            });
        }
        windows::add(folder.as_deref(), window, cx);
        this.show_menus(cx);
        if let Some(folder) = folder {
            // Opening can bring notices, which also need the complete window.
            cx.defer_in(window, |this, window, cx| {
                this.set_folder(folder, window, cx);
            });
        }
        this
    }

    #[cfg(test)]
    pub fn set_history(&mut self, path: PathBuf) {
        self.history_path = Some(path);
    }

    // Project

    fn set_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.remember(cx);
        let chosen = dunce::canonicalize(&folder).unwrap_or(folder);
        let folder = real_folder(&chosen);
        if folder != chosen {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            let message = format!("Opened {name}, the CMake project of STM32CubeMX2.");
            window.push_notification(Notification::info(message), cx);
        }
        windows::shows(&folder, window, cx);
        self.change_history(|history| history.add_folder(folder.clone()));
        self.documents.clear();
        self.active = 0;
        self.beside = None;
        self.right = false;
        self.sheets.clear();
        self.sheet = None;
        self.git.update(cx, |git, cx| git.open(&folder, cx));
        self.places.clear();
        self.closed.clear();
        self.size = None;
        self.tests = None;
        self.device = None;
        self.analysis.forget();
        self.breakpoints
            .update(cx, |breakpoints, _| breakpoints.reset());
        self.project
            .update(cx, |project, cx| project.open(&folder, cx));
        self.assistant
            .update(cx, |assistant, cx| assistant.open_folder(&folder, cx));
        self.folder = Some(folder.clone());
        self.show_menus(cx);
        self.shell
            .update(cx, |shell, cx| shell.set_folder(folder.clone(), cx));
        if !self.restore(&folder, window, cx) {
            let mut first = FIRST_FILES.iter().map(Path::new);
            if let Some(path) = first.find_map(|file| files::as_named(&folder, file)) {
                self.open(path, window, cx);
            }
        }
        self.read_folder(HashSet::new(), true, cx);
        self.offer_guide(window, cx);
        if self.project.read(cx).exists() {
            self.look_for_needs(window, cx);
        }
        // What the project before needed says nothing about this one.
        window.defer(cx, |window, cx| {
            window.remove_notification::<MissingNeeds>(cx);
        });
        self.recover(window, cx);
        if self.has_other_copies() {
            let message =
                "Unsaved copies are available. Choose File → Show Recovery Copies to review them.";
            window.push_notification(Notification::info(message), cx);
        }
        cx.notify();
    }

    /// Writes down which files and breakpoints there are.
    fn remember(&self, cx: &App) {
        let (Some(history), Some(folder)) = (&self.history_path, &self.folder) else {
            return;
        };
        let mut desk = Desk {
            folder: folder.clone(),
            ..Desk::default()
        };
        let active = self.documents.get(self.active);
        desk.active = active.map(|document| desk.shorten(&document.path()));
        let beside = self.beside().map(|index| &self.documents[index]);
        desk.beside = beside.map(|document| desk.shorten(&document.path()));
        desk.right = self.right;
        let files = self.documents.iter().map(|document| {
            let cursor = document.editor.read(cx).cursor_position();
            OpenFile {
                path: desk.shorten(&document.path()),
                line: cursor.line,
                column: cursor.character,
            }
        });
        desk.files = files.collect();
        self.breakpoints.read(cx).remember(&mut desk);
        desk.save(history);
    }

    fn remember_later(&mut self, cx: &mut Context<Self>) {
        if self.history_path.is_none() {
            return;
        }
        self.remembering = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REMEMBER_AFTER).await;
            this.update(cx, |this, cx| this.remember(cx)).ok();
        });
    }

    /// Opens what was open the last time. False if nothing is known.
    fn restore(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let history = self.history_path.as_deref();
        let Some(desk) = history.and_then(|history| Desk::load(history, folder)) else {
            return false;
        };
        self.breakpoints.update(cx, |breakpoints, cx| {
            breakpoints.restore(&desk);
            cx.notify();
        });
        for file in &desk.files {
            let path = desk.find(&file.path);
            let Some(path) = path.and_then(|path| files::as_named(folder, &path)) else {
                continue;
            };
            if self.open(path, window, cx) {
                let cursor = Position::new(file.line, file.column);
                self.documents[self.active].show(cursor, 0, window, cx);
            }
        }
        let active = desk.active.as_ref().map(|path| folder.join(path));
        let active = active.and_then(|path| self.documents.iter().position(|d| d.is(&path)));
        self.active = active.unwrap_or(0);
        let beside = desk.beside.as_ref().map(|path| folder.join(path));
        let mut documents = self.documents.iter();
        let beside = beside.and_then(|path| documents.find(|d| d.is(&path)));
        self.beside = beside.map(|document| document.editor.entity_id());
        self.right = desk.right && self.beside.is_some();
        true
    }

    /// A new project needs a chip and a probe before it can be debugged.
    fn offer_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        // Tests keep no history, and everybody else is asked once.
        let wanted = self.history_path.is_some()
            && !self.project.read(cx).exists()
            && !self.history.without_guide.contains(folder);
        if wanted {
            cx.defer_in(window, |this, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.open_guide(window, cx);
                }
            });
        }
    }

    /// Tells what is not installed, with a button that leads to it. The guide
    /// has a page for that, so this is for projects that were opened before.
    fn look_for_needs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Tests keep no history, and depend on no installed program.
        let Some(folder) = self.folder.clone().filter(|_| self.history_path.is_some()) else {
            return;
        };
        let (root, compiler) = (folder.clone(), preferences::get(cx).tools.compiler.clone());
        let looking = cx.background_executor().spawn(async move {
            let needs = client::needs::inspect(&root, compiler.as_deref());
            let names = needs.missing().map(|check| check.full_name());
            names.collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let names = looking.await;
            this.update_in(cx, |this, window, cx| {
                if this.folder.as_ref() == Some(&folder) && !names.is_empty() {
                    this.tell_needs(&names, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn tell_needs(&self, names: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let text = format!("Not installed, but needed to build: {}", names.join(", "));
        let view = cx.entity();
        let note = Notification::warning(text)
            .id::<MissingNeeds>()
            .autohide(false)
            .action(move |_, _, cx| {
                let view = view.clone();
                Button::new("show-needs")
                    .primary()
                    .small()
                    .icon(crate::pages::Act::Install.icon())
                    .label("Install")
                    .on_click(cx.listener(move |note, _, window, cx| {
                        note.dismiss(window, cx);
                        view.update(cx, |this, cx| this.open_settings(Page::Needs, window, cx));
                    }))
            });
        window.push_notification(note, cx);
    }

    pub(crate) fn open_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let (choose, open, debug, skip) = (view.clone(), view.clone(), view.clone(), view);
        let callbacks = GuideCallbacks {
            choose_folder: Rc::new(move |window, cx| {
                choose.update(cx, |this, cx| this.choose_folder(&OpenFolder, window, cx));
            }),
            open_folder: Rc::new(move |folder, window, cx| {
                open.update(cx, |this, cx| this.switch_folder(folder, window, cx));
            }),
            debug: Rc::new(move |window, cx| {
                debug.update(cx, |this, cx| this.start_debugging(window, cx));
            }),
            skipped: Rc::new(move |cx| skip.update(cx, |this, _| this.skip_guide())),
        };
        let (session, history) = (self.session.clone(), self.history.clone());
        // The guide reads this view while it opens.
        window.defer(cx, move |window, cx| {
            preferences::open_guide(&session, &history, callbacks, window, cx);
        });
    }

    fn skip_guide(&mut self) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.change_history(|history| {
            if !history.without_guide.contains(&folder) {
                history.without_guide.push(folder);
            }
        });
    }

    /// The help under the pointer lies above everything else.
    pub(crate) fn hide_help(&self, cx: &mut Context<Self>) {
        for document in &self.documents {
            let editor = document.editor.clone();
            editor.update(cx, |editor, cx| editor.clear_hover_state(cx));
        }
    }

    pub(crate) fn open_settings(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.session.clone();
        window.defer(cx, move |window, cx| {
            // It would stay there after the installation.
            window.remove_notification::<MissingNeeds>(cx);
            preferences::open(page, &session, window, cx);
        });
    }

    /// Reads the folder again on another thread.
    fn read_folder(&mut self, expanded: HashSet<PathBuf>, first: bool, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let scanned = cx.background_executor().spawn({
            let folder = folder.clone();
            async move { (files::scan(&folder), built::entry(&folder)) }
        });
        self.scan = cx.spawn(async move |this, cx| {
            let (entries, made) = scanned.await;
            this.update(cx, |this, cx| {
                this.show_files(folder, &entries, made, expanded, first, cx);
            })
            .ok();
        });
    }

    fn show_files(
        &mut self,
        folder: PathBuf,
        entries: &[Entry],
        made: Option<Entry>,
        mut expanded: HashSet<PathBuf>,
        first: bool,
        cx: &mut Context<Self>,
    ) {
        if first {
            let folders = entries.iter().filter(|entry| entry.children.is_some());
            expanded.extend(folders.map(|entry| entry.path.clone()));
        } else {
            expanded.extend(files::expanded(&self.tree_items));
        }
        self.tree_items = files::tree_items(entries, &expanded);
        // Search and replace leave these out.
        self.tree_items
            .extend(files::tree_items(made.as_slice(), &expanded));
        let items = self.tree_items.clone();
        self.files.update(cx, |tree, cx| tree.set_items(items, cx));
        let all = files::flatten(entries);
        self.search
            .update(cx, |search, _| search.set_files(folder, all.clone()));
        self.all_files = Rc::new(all);
        cx.notify();
    }

    #[cfg(feature = "measure")]
    pub(crate) fn expand(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.read_folder(HashSet::from([folder]), false, cx);
    }

    /// Looks only while the user can see it. Other files are read again when the
    /// window gets the focus.
    fn follow_repository(window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                let look = this.update_in(cx, |this, window, cx| {
                    let look = window.is_window_active();
                    look.then(|| this.git.read(cx).is_outdated(cx))
                });
                let Ok(look) = look else { return };
                if let Some(look) = look
                    && look.await
                {
                    this.update_in(cx, |this, window, cx| {
                        // An action of our own reads everything at its end.
                        if this.git.read(cx).busy().is_none() {
                            this.refresh(window, cx);
                        }
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    /// Follows changes by other programs, for example Git or CubeMX.
    pub(crate) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.read_folder(HashSet::new(), false, cx);
        self.git.update(cx, |git, cx| git.refresh(cx));
        for document in &mut self.documents {
            let Ok(text) = files::read(&document.path()) else {
                // Deleted or unreadable: the text here is now the only one.
                document.modified = true;
                continue;
            };
            if text == *document.saved_text {
                continue;
            }
            if document.modified {
                let message = format!(
                    "{} also changed on disk. Saving replaces that version.",
                    document.name()
                );
                document.saved_text = text.into();
                window.push_notification(Notification::warning(message), cx);
            } else {
                document.reload(text, window, cx);
            }
        }
        self.project.update(cx, |project, cx| project.reload(cx));
        // The project may have been configured since the last time.
        self.assistant
            .update(cx, |assistant, cx| assistant.start(&folder, cx));
        self.send_all(cx);
        cx.notify();
    }

    fn settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for document in &self.documents {
            document.apply_settings(window, cx);
            self.update_problems(&document.path(), cx);
        }
        if let Some(folder) = self.folder.clone() {
            self.assistant
                .update(cx, |assistant, cx| assistant.start(&folder, cx));
        }
        self.send_all(cx);
        cx.notify();
    }

    fn recovery_folder(&self) -> Option<PathBuf> {
        Some(Desk::recovery(
            self.history_path.as_deref()?,
            self.folder.as_deref()?,
        ))
    }

    fn recovery_file(&self) -> Option<PathBuf> {
        std::fs::read_dir(self.recovery_folder()?)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|ext| ext == "txt") && p.is_file())
    }

    /// Puts the text that was lost in a crash back into the editor. It is not
    /// saved, and one undo shows the text of the file.
    fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.recovery_folder() else {
            return;
        };
        let mut names = Vec::new();
        for lost in crate::recovery::lost(&folder) {
            let on_disk = crate::files::read(&lost.file).unwrap_or_default();
            if on_disk == lost.text {
                lost.copy.discard();
                continue;
            }
            // Somebody else changed the file, so the copy stays for the user.
            if !lost.fits(&on_disk) || !self.open(lost.file.clone(), window, cx) {
                continue;
            }
            let document = &mut self.documents[self.active];
            if document.recovery.is_none() {
                document.replace(&lost.text, window, cx);
                document.recovery = Some(lost.copy);
                document.modified = true;
                names.push(document.name());
            }
        }
        if !names.is_empty() {
            let message = format!(
                "Unsaved text of {} is back. Save it, or undo to return to the file.",
                names.join(", ")
            );
            window.push_notification(Notification::info(message), cx);
        }
    }

    /// Whether there are copies that belong to no open file.
    fn has_other_copies(&self) -> bool {
        let Some(folder) = self.recovery_folder() else {
            return false;
        };
        let known = |path: &PathBuf| {
            let mut copies = self.documents.iter().filter_map(|d| d.recovery.as_ref());
            copies.any(|copy| copy.path == *path)
        };
        let copies = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut copies = copies.map(|entry| entry.path());
        copies.any(|path| path.extension().is_some_and(|end| end == "txt") && !known(&path))
    }

    /// Folds or unfolds the block with the cursor.
    pub(crate) fn toggle_fold(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.front() {
            document.toggle_fold(window, cx);
        }
    }

    pub(crate) fn fold_all(&self, folded: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.front() {
            document.fold_all(folded, window, cx);
        }
    }

    pub(crate) fn reveal_recovery(
        &mut self,
        _: &crate::RevealRecovery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.recovery_file() {
            cx.reveal_path(&path);
        } else {
            window.push_notification(
                Notification::info("No recovery copies for this project."),
                cx,
            );
        }
    }

    pub(crate) fn new_project(
        &mut self,
        _: &crate::NewProject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_project(crate::wizard::Start::New, window, cx);
    }

    pub(crate) fn start_project(
        &self,
        start: crate::wizard::Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<crate::wizard::Wizard> {
        let view = cx.entity();
        let wizard = crate::wizard::open(
            start,
            self.place_for_projects(),
            move |path, page, window, cx| {
                view.update(cx, |this, cx| {
                    this.ask_about_changes(
                        this.modified(),
                        move |this, window, cx| {
                            this.set_folder(path.clone(), window, cx);
                            let Some(page) = page.clone() else { return };
                            let folder = this.folder.clone();
                            cx.defer_in(window, move |this, window, cx| {
                                if this.folder == folder {
                                    this.build(window, cx);
                                    let session = this.session.clone();
                                    page.update(cx, |page, cx| {
                                        page.follow_build(session, window, cx);
                                    });
                                }
                            });
                        },
                        window,
                        cx,
                    );
                });
            },
            window,
            cx,
        );
        self.follow_wizard(&wizard, cx);
        let projects = self.history.folders.clone();
        wizard.update(cx, |wizard, cx| wizard.used_lately(projects, cx));
        wizard
    }

    /// Remembers where the project was created.
    pub(crate) fn follow_wizard(
        &self,
        wizard: &Entity<crate::wizard::Wizard>,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe(wizard, |this, _, created: &crate::wizard::Created, _| {
            let parent = created.0.clone();
            this.change_history(|history| history.projects_folder = Some(parent));
        })
        .detach();
    }

    /// Where the last new project was created, or beside the open one. The
    /// first one of all gets a folder of its own, which need not exist yet.
    pub(crate) fn place_for_projects(&self) -> Option<PathBuf> {
        let last = self.history.projects_folder.clone();
        let last = last.filter(|folder| folder.is_dir());
        let beside = || Some(self.folder.as_deref()?.parent()?.to_owned());
        let home = || Some(std::env::home_dir()?.join("blinkwright_projects"));
        last.or_else(beside).or_else(home)
    }

    pub(crate) fn choose_folder(
        &mut self,
        _: &OpenFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await
                && let Some(folder) = paths.pop()
            {
                this.update_in(cx, |this, window, cx| {
                    this.switch_folder(folder, window, cx)
                })
                .ok();
            }
        })
        .detach();
    }

    pub(crate) fn switch_folder(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = window.window_handle().window_id();
        if windows::bring_forward(&folder, Some(own), cx) {
            return;
        }
        self.ask_about_changes(
            self.modified(),
            move |this, window, cx| this.set_folder(folder.clone(), window, cx),
            window,
            cx,
        );
    }

    // Documents

    /// The file in front, unless another kind of tab is.
    pub(crate) fn front(&self) -> Option<&Document> {
        self.documents
            .get(self.active)
            .filter(|_| self.sheet.is_none())
    }

    /// The other file on screen, if the editor is divided.
    pub(crate) fn beside(&self) -> Option<usize> {
        let editor = self.beside?;
        let mut documents = self.documents.iter();
        let index = documents.position(|d| d.editor.entity_id() == editor)?;
        (index != self.active).then_some(index)
    }

    /// Brings a file to the front. One that is on screen keeps its place.
    pub(crate) fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.beside() == Some(index) {
            let old = self.documents.get(self.active);
            self.beside = old.map(|document| document.editor.entity_id());
            self.right = !self.right;
        }
        self.active = index;
        self.sheet = None;
        self.remember_later(cx);
        cx.notify();
    }

    /// Shows a file to the right of the one in front, which stays.
    pub(crate) fn open_beside(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.front().map(|document| document.editor.entity_id());
        let Some(old) = old else {
            self.open(path, window, cx);
            return;
        };
        // The file in front takes the left side.
        self.beside = None;
        if !self.open(path, window, cx) {
            return;
        }
        if self.documents[self.active].editor.entity_id() == old {
            let message = "Open another file, to see both side by side.";
            return window.push_notification(Notification::info(message), cx);
        }
        self.beside = Some(old);
        self.right = true;
        self.focus_front(window, cx);
    }

    /// Shows a file of the tabs to the right. If it is the one in front, another
    /// one takes the left side.
    pub(crate) fn show_beside(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_front = self.front().is_some_and(|document| document.is(&path));
        let other = self.documents.iter().position(|d| !d.is(&path));
        if let (true, Some(other)) = (in_front, self.beside().or(other)) {
            self.activate(other, cx);
        }
        self.open_beside(path, window, cx);
    }

    /// Divides the editor, or shows only the file in front again.
    pub(crate) fn split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.beside().is_some() {
            self.beside = None;
            self.right = false;
            self.remember_later(cx);
            return cx.notify();
        }
        let next = (self.active + 1..self.documents.len()).next();
        let other = next.or_else(|| self.active.checked_sub(1));
        let path = other.or(Some(self.active));
        if let Some(document) = path.and_then(|index| self.documents.get(index)) {
            self.open_beside(document.path(), window, cx);
        }
    }

    fn focus_front(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.front() {
            document
                .editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    /// Shows a tab, in the place of another one of its kind.
    pub(crate) fn show_sheet(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        // Shortcuts get lost if the focus stays in the editor behind it.
        self.focus.focus(window, cx);
        let kind = std::mem::discriminant(&sheet);
        let known = self
            .sheets
            .iter()
            .position(|other| std::mem::discriminant(other) == kind);
        self.sheet = Some(match known {
            Some(index) => {
                self.sheets[index] = sheet;
                index
            }
            None => {
                self.sheets.push(sheet);
                self.sheets.len() - 1
            }
        });
        cx.notify();
    }

    pub(crate) fn close_sheet(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        self.sheets.remove(index);
        self.sheet = match self.sheet {
            Some(front) if front == index => None,
            Some(front) if front > index => Some(front - 1),
            other => other,
        };
        cx.notify();
    }

    /// Compares the open files with the last commit. `again` reads it anew.
    fn compare_all(&mut self, again: bool, cx: &mut Context<Self>) {
        for index in 0..self.documents.len() {
            self.compare_line_by_line(index, again, cx);
        }
    }

    /// Marks the lines of one file that differ from the last commit.
    fn compare_line_by_line(&mut self, index: usize, again: bool, cx: &mut Context<Self>) {
        let document = &mut self.documents[index];
        let git = self.git.read(cx);
        let place = git.repository().cloned().zip(git.inside(&document.path()));
        let Some((repository, path)) = place else {
            document.set_changes(Vec::new(), cx);
            return;
        };
        let text = document.editor.read(cx).value();
        let known = document.committed.clone().filter(|_| !again);
        let editor = document.editor.entity_id();
        let task = cx.background_executor().spawn(async move {
            let committed = match known {
                Some(committed) => committed,
                None => committed(&repository, &path, &text)?,
            };
            let text = if committed.converts {
                text.replace("\r\n", "\n")
            } else {
                text.to_string()
            };
            let changes = git::lines::changes(&committed.text, &text);
            Some((committed, changes))
        });
        document.comparing = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |this, cx| {
                let mut documents = this.documents.iter_mut();
                let Some(document) = documents.find(|d| d.editor.entity_id() == editor) else {
                    return;
                };
                let (committed, changes) = result.unzip();
                document.committed = committed;
                document.set_changes(changes.unwrap_or_default(), cx);
            })
            .ok();
        }));
    }

    /// Changes a file in the editor and saves it. `shown` is what the user saw.
    pub(crate) fn replace_text(
        &mut self,
        path: &Path,
        shown: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self
            .git
            .read(cx)
            .repository()
            .map(|git| git.root().join(path))
        else {
            return;
        };
        let front = self.sheet;
        if !self.open(root, window, cx) {
            return;
        }
        // The comparison stays in front.
        self.sheet = front;
        let document = &self.documents[self.active];
        let present = document.editor.read(cx).value().to_string();
        let windows = present != shown && present.contains("\r\n");
        let same = present == shown || (windows && present.replace("\r\n", "\n") == shown);
        if !same {
            let message = git::Error::Outdated.to_string();
            window.push_notification(Notification::warning(message), cx);
            self.git.update(cx, |git, cx| git.refresh(cx));
            return;
        }
        let text = if windows {
            text.replace('\n', "\r\n")
        } else {
            text
        };
        document.replace(&text, window, cx);
        self.write(self.active, window, cx);
    }

    /// Writes the text without conflicts, if nobody has changed the file.
    pub(crate) fn finish_conflict(
        &mut self,
        path: PathBuf,
        before: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self
            .git
            .read(cx)
            .repository()
            .map(|git| git.root().join(&path))
        else {
            return;
        };
        let unsaved = self.documents.iter().any(|d| d.is(&file) && d.modified);
        let problem = if unsaved {
            Some("Save the file in the editor first.".to_owned())
        } else if files::read(&file).ok().as_deref() != Some(before) {
            Some(git::Error::Outdated.to_string())
        } else {
            files::write(&file, &text)
                .err()
                .map(|error| storage::explain(&error))
        };
        if let Some(problem) = problem {
            window.push_notification(Notification::warning(problem), cx);
            self.git.update(cx, |git, cx| git.refresh(cx));
            return;
        }
        if let Some(index) = self
            .sheet
            .filter(|i| matches!(self.sheets[*i], Sheet::Conflict(_)))
        {
            self.close_sheet(index, window, cx);
        }
        self.refresh(window, cx);
        self.git_do(Action::Stage(vec![path]), cx);
    }

    /// Closes files that another branch does not have.
    pub(crate) fn forget_deleted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self
            .documents
            .iter()
            .filter(|d| !d.modified)
            .map(Document::path);
        let gone: Vec<_> = gone.filter(|path| !path.exists()).collect();
        for path in gone {
            self.drop_documents(&path, window, cx);
        }
    }

    /// The text in the editor is not wanted any more.
    pub(crate) fn forget_changes(&mut self, path: &Path) {
        if let Some(document) = self.documents.iter_mut().find(|d| d.is(path)) {
            document.discard_snapshot();
            document.modified = false;
        }
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(index) = self.documents.iter().position(|d| d.is(&path)) {
            self.activate(index, cx);
            return true;
        }
        if project::bytes::binary(&path) {
            crate::byte_view::open(path, window, cx);
            return false;
        }
        let text = match files::read(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                crate::byte_view::open(path, window, cx);
                return false;
            }
            Ok(text) => text,
            Err(error) => {
                let why = storage::explain(&error);
                let message = format!("Cannot open {}. {why}", file_name(&path));
                window.push_notification(error_note(message), cx);
                return false;
            }
        };
        let folder = self.folder.as_deref();
        let read_only = folder.and_then(|folder| built::origin(folder, &path));
        let mut document = Document::new(
            path,
            text,
            self.breakpoints.clone(),
            self.assistant.clone(),
            show_document(cx),
            window,
            cx,
        );
        document.read_only = read_only;
        cx.subscribe_in(
            &document.editor,
            window,
            |this, editor, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typed(editor.entity_id(), window, cx);
                }
            },
        )
        .detach();
        cx.observe_in(&document.editor, window, Self::hold_back_problem)
            .detach();
        cx.subscribe(
            &document.editor,
            |this, editor, event: &InputEditsEvent, cx| {
                let Some(document) = this.documents.iter().find(|d| d.editor == editor) else {
                    return;
                };
                let path = document.path();
                this.breakpoints.update(cx, |breakpoints, cx| {
                    for (edit, _) in event.edits() {
                        if breakpoints.edited(&path, edit) {
                            cx.notify();
                        }
                    }
                });
            },
        )
        .detach();
        self.documents.push(document);
        self.active = self.documents.len() - 1;
        self.sheet = None;
        self.compare_line_by_line(self.active, true, cx);
        self.send_all(cx);
        // The check of Zephyr also knows files that were not open.
        self.update_problems(&self.documents[self.active].path(), cx);
        self.update_halted_line(cx);
        self.remember_later(cx);
        cx.notify();
        true
    }

    /// Opens a place and remembers the current one for "Go back".
    pub fn open_at(
        &mut self,
        path: PathBuf,
        start: Position,
        length: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Such as the definition of a name that stands in its definition.
        let is_here = self.here(cx).is_some_and(|here| {
            let line = start.line;
            here.path == path && here.position.line == line
        });
        if !is_here {
            self.leave(cx);
        }
        self.show(path, start, length, window, cx);
    }

    fn here(&self, cx: &App) -> Option<Place> {
        let document = self.front()?;
        Some(Place {
            path: document.path(),
            position: document.editor.read(cx).cursor_position(),
        })
    }

    /// Remembers where the user is, before another file or place comes.
    pub(crate) fn leave(&mut self, cx: &App) {
        if let Some(here) = self.here(cx) {
            self.places.leave(here);
        }
    }

    /// Opens a file that the user has chosen.
    pub(crate) fn go_to_file(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.front().is_some_and(|document| document.is(&path)) {
            self.leave(cx);
        }
        self.open(path, window, cx);
    }

    pub(crate) fn show(
        &mut self,
        path: PathBuf,
        start: Position,
        length: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open(path, window, cx) {
            let document = &self.documents[self.active];
            document.show(start, length, window, cx);
            document
                .editor
                .update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.places.back(self.here(cx)) {
            self.show(place.path, place.position, 0, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.places.forward(self.here(cx)) {
            self.show(place.path, place.position, 0, window, cx);
        }
        cx.notify();
    }

    /// After each change: marks the tab, and later saves and tells clangd.
    /// A problem covers the lines around it, so it appears only for a pointer
    /// that rests on it.
    fn hold_back_problem(
        &mut self,
        editor: Entity<component::input::EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.iter_mut().find(|d| d.editor == editor) else {
            return;
        };
        let Some(problem) = document.hold_back_problem(cx) else {
            return;
        };
        document.wait_with_problem(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(POINTER_RESTS).await;
            this.update_in(cx, |this, window, cx| {
                if let Some(document) = this.documents.iter_mut().find(|d| d.editor == editor) {
                    document.show_problem(&problem, window, cx);
                }
            })
            .ok();
        }));
    }

    fn typed(&mut self, editor: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self
            .documents
            .iter_mut()
            .find(|d| d.editor.entity_id() == editor)
        else {
            return;
        };
        document.modified = document.editor.read(cx).value() != document.saved_text;
        document.hide_problem(cx);
        document.select_first_parameter(cx);
        let save = document.modified && preferences::get(cx).editor.save_automatically;
        document.after_typing = Some(cx.spawn_in(window, async move |this, cx| {
            let timer = |time| cx.background_executor().timer(time);
            timer(SEND_AFTER).await;
            this.update_in(cx, |this, window, cx| {
                this.send_all(cx);
                this.follow_names(true, cx);
                let edited = this
                    .documents
                    .iter()
                    .position(|d| d.editor.entity_id() == editor);
                if let Some(index) = edited {
                    this.compare_line_by_line(index, false, cx);
                }
                if let Some(folder) = this.recovery_folder()
                    && let Some(document) = this
                        .documents
                        .iter_mut()
                        .find(|d| d.editor.entity_id() == editor)
                    && let Err(error) = document.snapshot(&folder, cx)
                {
                    window.push_notification(
                        Notification::warning(format!(
                            "Cannot save a recovery copy, so save your work now. {}",
                            storage::explain(&error)
                        )),
                        cx,
                    );
                }
            })
            .ok();
            if save {
                cx.background_executor()
                    .timer(SAVE_AFTER - SEND_AFTER)
                    .await;
                this.update_in(cx, |this, window, cx| {
                    let index = this
                        .documents
                        .iter()
                        .position(|d| d.editor.entity_id() == editor);
                    if let Some(index) = index {
                        // Without formatting: code must not move while typing.
                        this.write(index, window, cx);
                    }
                })
                .ok();
            }
        }));
        self.share_unsaved(cx);
        cx.notify();
    }

    pub(crate) fn send_all(&mut self, cx: &mut Context<Self>) {
        for document in &self.documents {
            let text = document.editor.read(cx).text().clone();
            let path = document.path();
            self.assistant
                .update(cx, |assistant, cx| assistant.look_at(&path, &text, cx));
            if self.session.read(cx).problems().has(&path) {
                self.session.update(cx, |session, cx| {
                    session.text_changed(&path, &text.to_string(), cx);
                });
            }
        }
    }

    fn update_problems(&self, path: &Path, cx: &mut Context<Self>) {
        let Some(document) = self.documents.iter().find(|d| d.is(path)) else {
            return;
        };
        let underline = preferences::get(cx).assistance.underline_problems;
        let problems: Vec<_> = self
            .assistant
            .read(cx)
            .problems()
            .filter(|(file, _)| underline && *file == path)
            .map(|(_, problem)| problem.clone())
            .collect();
        document.show_problems(problems.iter(), cx);
    }

    pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.front() else {
            return;
        };
        if preferences::get(cx).editor.format_on_save && files::has_style(&document.path()) {
            self.format(true, window, cx);
        } else {
            self.write(self.active, window, cx);
        }
    }

    pub(crate) fn save_all(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.modified()
            .into_iter()
            .all(|index| self.write(index, window, cx))
    }

    fn write(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let document = &mut self.documents[index];
        let path = document.path();
        let text = document.editor.read(cx).value();
        if let Err(error) = files::write(&path, &text) {
            let why = storage::explain(&error);
            let message = format!("Cannot save {}. {why}", document.name());
            window.push_notification(error_note(message), cx);
            return false;
        }
        document.discard_snapshot();
        document.saved_text = text;
        document.modified = false;
        self.assistant
            .update(cx, |assistant, cx| assistant.saved(&path, cx));
        self.git.update(cx, |git, cx| git.refresh(cx));
        self.share_unsaved(cx);
        cx.notify();
        true
    }

    /// Formats the active file, and then saves it if asked to.
    pub(crate) fn format(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.front() else {
            return;
        };
        let path = document.path();
        if document.read_only.is_some() {
            return;
        }
        if !files::has_style(&path) {
            let message = "Formatting needs a .clang-format file in the project.";
            window.push_notification(Notification::info(message), cx);
            return;
        }
        let editor = document.editor.clone();
        let text = editor.read(cx).text().clone();
        let tab = files::indentation(&text.to_string(), 4);
        let request = self.assistant.update(cx, |assistant, _| {
            assistant.format(&path, &text, tab.tab_size as u32, !tab.hard_tabs)
        });
        cx.spawn_in(window, async move |this, cx| {
            let edits = match request {
                Some(request) => request.await,
                None => Ok(Vec::new()),
            };
            this.update_in(cx, |this, window, cx| {
                match edits {
                    Ok(mut edits) => editor.update(cx, |editor, cx| {
                        // The positions are only right for the text that was sent.
                        if *editor.text() == text {
                            // From the end, so that earlier positions stay right.
                            edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
                            editor.apply_lsp_edits(&edits, window, cx);
                        }
                    }),
                    Err(error) => {
                        let message = format!("Cannot format: {error}");
                        window.push_notification(error_note(message), cx);
                    }
                }
                if let Some(index) = this.documents.iter().position(|d| d.editor == editor)
                    && save
                {
                    this.write(index, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn edit_lines(
        &mut self,
        command: LineCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(document) = self.front().filter(|one| one.read_only.is_none()) {
            document.edit_lines(command, window, cx);
        }
    }

    pub(crate) fn switch_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.front() else {
            return;
        };
        let (path, text) = (document.path(), document.editor.read(cx).text().clone());
        let Some(request) = self
            .assistant
            .update(cx, |assistant, _| assistant.counterpart(&path, &text))
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let found = request.await;
            this.update_in(cx, |this, window, cx| match found {
                Some(path) => {
                    this.open(path, window, cx);
                }
                None => {
                    let message = "No matching header or source file found.";
                    window.push_notification(Notification::info(message), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    // Unsaved changes

    pub(crate) fn modified(&self) -> Vec<usize> {
        (0..self.documents.len())
            .filter(|&index| self.documents[index].modified)
            .collect()
    }

    /// Runs `then` at once, or after the user decided about unsaved files.
    pub(crate) fn ask_about_changes(
        &mut self,
        files: Vec<usize>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if files.is_empty() {
            then(self, window, cx);
            return;
        }
        let documents: Vec<_> = files.iter().map(|&index| &self.documents[index]).collect();
        let names: Vec<_> = documents.iter().map(|d| d.name()).collect();
        let paths: Vec<_> = documents.iter().map(|d| d.path()).collect();
        let view = cx.entity();
        dialogs::unsaved(
            &names,
            move |save, window, cx| {
                view.update(cx, |this, cx| {
                    let saved = !save
                        || paths.iter().all(|path| {
                            let index = this.documents.iter().position(|d| d.is(path));
                            index.is_none_or(|index| this.write(index, window, cx))
                        });
                    if saved {
                        if !save {
                            for document in &mut this.documents {
                                if paths.contains(&document.path()) {
                                    document.discard_snapshot();
                                }
                            }
                        }
                        then(this, window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    pub(crate) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(index) else {
            return;
        };
        let path = document.path();
        let files = document.modified.then_some(index).into_iter().collect();
        self.ask_about_changes(
            files,
            move |this, window, cx| this.drop_documents(&path, window, cx),
            window,
            cx,
        );
    }

    /// Closes several files, with one question for all that are changed.
    pub(crate) fn close_tabs(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let documents = self.documents.iter().enumerate();
        let changed = documents.filter(|(_, d)| d.modified && paths.contains(&d.path()));
        let files = changed.map(|(index, _)| index).collect();
        self.ask_about_changes(
            files,
            move |this, window, cx| {
                for path in &paths {
                    this.drop_documents(path, window, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Puts a file at the place of another one in the row of tabs.
    pub(crate) fn move_tab(&mut self, path: &Path, to: usize, cx: &mut Context<Self>) {
        let Some(from) = self.documents.iter().position(|d| d.is(path)) else {
            return;
        };
        let active = self.documents[self.active].path();
        let document = self.documents.remove(from);
        let to = to.min(self.documents.len());
        self.documents.insert(to, document);
        let active = self.documents.iter().position(|d| d.is(&active));
        self.active = active.unwrap_or(0);
        self.remember_later(cx);
        cx.notify();
    }

    /// Closes a file, or all files of a folder, without a question.
    fn drop_documents(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.documents.get(self.active).map(Document::path);
        let mut closed = Vec::new();
        self.documents.retain_mut(|document| {
            let keep = !document.path().starts_with(path);
            if !keep {
                document.discard_snapshot();
                closed.push(document.path());
            }
            keep
        });
        for path in closed {
            self.closed.retain(|known| *known != path);
            self.closed.push(path.clone());
            self.assistant
                .update(cx, |assistant, cx| assistant.close(&path, cx));
        }
        let beside = self.beside();
        self.active = active
            .and_then(|path| self.documents.iter().position(|d| d.is(&path)))
            // The file beside it is on screen already.
            .or(beside)
            .unwrap_or_else(|| self.active.min(self.documents.len().saturating_sub(1)));
        if self.beside().is_none() {
            self.beside = None;
            self.right = false;
        }
        self.focus.focus(window, cx);
        self.remember_later(cx);
        self.share_unsaved(cx);
        cx.notify();
    }

    /// Closes the window for a new version, if nothing is cut off by that.
    pub(crate) fn restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if session.connection().is_some() || session.is_busy() {
            let text =
                "Stop debugging and wait for the build first. Then restart in Settings → Updates.";
            return window.push_notification(Notification::warning(text), cx);
        }
        let folder = self.folder.clone();
        let own = folder.clone();
        let work = cx
            .background_executor()
            .spawn(async move { updates::work(own.as_deref()) });
        cx.spawn_in(window, async move |this, cx| {
            let work = work.await;
            this.update_in(cx, |_, window, cx| {
                if let Some(work) = work {
                    let text = format!("{work}. Finish that first, then restart.");
                    return window.push_notification(Notification::warning(text), cx);
                }
                let others = windows::other_projects(window, cx);
                updating::restart_with(folder, others, cx);
                windows::close_all(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Closes the window, after a question if something is not saved.
    pub(crate) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        updating::forget_restart(cx);
        if self.window_may_close(window, cx) {
            window.remove_window();
        }
    }

    /// The program ends. Asks about files that are not saved, and goes on with the
    /// other windows after the answer. False if there is nothing to ask.
    pub fn asks_before_quitting(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.may_close || self.modified().is_empty() {
            return false;
        }
        window.activate_window();
        self.ask_before_closing(windows::close_all, window, cx);
        true
    }

    /// Answers whether the window may close now.
    pub fn window_may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let modified = self.modified();
        if self.may_close || modified.is_empty() {
            self.remember(cx);
            self.session.update(cx, |session, _| session.close());
            self.assistant.update(cx, |assistant, _| assistant.end());
            return true;
        }
        self.ask_before_closing(|_| {}, window, cx);
        false
    }

    fn ask_before_closing(
        &mut self,
        then: fn(&mut App),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_about_changes(
            self.modified(),
            move |this, window, cx| {
                this.may_close = true;
                this.remember(cx);
                this.session.update(cx, |session, _| session.close());
                window.remove_window();
                then(cx);
            },
            window,
            cx,
        );
    }

    // File panel

    pub(crate) fn new_file(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        dialogs::ask_name(
            "New file",
            "Create",
            "",
            move |name, window, cx| {
                let path = folder.join(name);
                files::create(&path).map_err(|error| problem(name, &error))?;
                view.update(cx, |this, cx| {
                    let parents = path.ancestors().skip(1).map(Path::to_owned).collect();
                    this.read_folder(parents, false, cx);
                    this.open(path, window, cx);
                });
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn new_folder(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        dialogs::ask_name(
            "New folder",
            "Create",
            "",
            move |name, _, cx| {
                let path = folder.join(name);
                if path.exists() {
                    return Err(format!("{name} already exists."));
                }
                std::fs::create_dir_all(&path).map_err(|error| problem(name, &error))?;
                view.update(cx, |this, cx| {
                    let parents = path.ancestors().map(Path::to_owned).collect();
                    this.read_folder(parents, false, cx);
                });
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn rename(&mut self, old: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let value = file_name(&old);
        dialogs::ask_name(
            "Rename",
            "Rename",
            &value,
            move |name, _, cx| {
                let new = old.with_file_name(name);
                if new == old {
                    return Ok(());
                }
                files::rename(&old, &new).map_err(|error| problem(name, &error))?;
                view.update(cx, |this, cx| this.renamed(&old, &new, cx));
                Ok(())
            },
            window,
            cx,
        );
    }

    fn renamed(&mut self, old: &Path, new: &Path, cx: &mut Context<Self>) {
        let moved = |path: &Path| match path.strip_prefix(old) {
            Ok(rest) if rest.as_os_str().is_empty() => Some(new.to_owned()),
            Ok(rest) => Some(new.join(rest)),
            Err(_) => None,
        };
        for document in &self.documents {
            let path = document.path();
            if let Some(new_path) = moved(&path) {
                self.assistant
                    .update(cx, |assistant, cx| assistant.close(&path, cx));
                document.rename(new_path, cx);
            }
        }
        self.places.renamed(moved);
        self.breakpoints
            .update(cx, |breakpoints, _| breakpoints.renamed(old, new));
        // An open folder stays open under its new name.
        let mut open = files::expanded(&self.tree_items);
        open = open.iter().filter_map(|path| moved(path)).collect();
        self.read_folder(open, false, cx);
        self.send_all(cx);
        cx.notify();
    }

    pub(crate) fn delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let name = file_name(&path);
        let unsaved = self
            .documents
            .iter()
            .any(|d| d.modified && d.path().starts_with(&path));
        let mut question = Question::new(format!("Move {name} to the trash?"));
        if unsaved {
            question = question.note(Tone::Danger, "Unsaved changes will be lost", "");
        }
        let question = question.note(Tone::Safe, "You can restore it from the trash", "");
        let answer: Answer = Box::new(move |window, cx| {
            if let Err(error) = files::move_to_trash(&path) {
                let why = files::why_not_deleted(&error);
                let message = format!("Cannot delete {}. {why}", file_name(&path));
                window.push_notification(error_note(message), cx);
                return;
            }
            view.update(cx, |this, cx| {
                this.drop_documents(&path, window, cx);
                this.breakpoints
                    .update(cx, |breakpoints, _| breakpoints.removed(&path));
                this.read_folder(HashSet::new(), false, cx);
            });
        });
        question.ask(vec![("Move to trash", answer)], window, cx);
    }

    // Finding

    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let mut commands = COMMANDS.to_vec();
        if self.wants_misra(cx) {
            commands.extend(MISRA_COMMANDS);
        }
        let find = {
            let view = cx.weak_entity();
            move |query: &str, cx: &mut App| {
                view.update(cx, |this, cx| this.names(query, cx)).ok()?
            }
        };
        let content = Content {
            folder: self.folder.clone().unwrap_or_default(),
            files: self.all_files.clone(),
            commands,
            symbols: Vec::new(),
            find: Some(Rc::new(find)),
        };
        let hint = "Go to a file, a function or a variable, or find a command";
        let go = move |chosen: Chosen, window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| match chosen {
                Chosen::Place(path, start) => {
                    this.open_at(path.to_owned(), start, 0, window, cx);
                }
                Chosen::File(path) => {
                    this.leave(cx);
                    if this.open(path.to_owned(), window, cx) {
                        let editor = this.documents[this.active].editor.clone();
                        editor.update(cx, |editor, cx| editor.focus(window, cx));
                    }
                }
            });
        };
        palette::open(hint, content, go, window, cx);
    }

    /// Asks clangd for names of the project like this one.
    fn names(&self, query: &str, cx: &mut Context<Self>) -> Option<Task<Vec<Symbol>>> {
        let folder = self.folder.clone()?;
        let front = self.front();
        let front = front.map(|front| (front.path(), front.editor.read(cx).text().clone()));
        let assistant = self.assistant.clone();
        let request = assistant.update(cx, |assistant, _| assistant.names(query, &folder, front));
        Some(cx.background_spawn(request?))
    }

    /// Offers the functions, types and variables of the active file.
    pub(crate) fn go_to_symbol(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_name("Go to a name in this file", |all| all, window, cx);
    }

    /// Offers only the functions of the active file.
    pub(crate) fn go_to_function(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_name(
            "Go to a function in this file",
            names::functions,
            window,
            cx,
        );
    }

    fn choose_name(
        &mut self,
        hint: &'static str,
        shown: fn(Vec<Symbol>) -> Vec<Symbol>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.front() else {
            return;
        };
        let (path, text) = (document.path(), document.editor.read(cx).text().clone());
        let assistant = self.assistant.clone();
        let request = assistant.update(cx, |assistant, _| assistant.symbols(&path, &text));
        let Some(request) = request else {
            return self.needs_clangd(window, cx);
        };
        cx.spawn_in(window, async move |this, cx| {
            let symbols = shown(request.await.unwrap_or_default());
            let view = this.clone();
            this.update_in(cx, |_, window, cx| {
                let go = move |chosen: Chosen, window: &mut Window, cx: &mut App| {
                    let Chosen::Place(path, start) = chosen else {
                        return;
                    };
                    view.update(cx, |this, cx| {
                        this.open_at(path.to_owned(), start, 0, window, cx);
                    })
                    .ok();
                };
                let content = Content {
                    symbols,
                    ..Content::default()
                };
                palette::open(hint, content, go, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Asks for the names of the file in front, after it changed or if another
    /// one is there.
    fn follow_names(&mut self, changed: bool, cx: &mut Context<Self>) {
        let Some(front) = self.front() else { return };
        let path = front.path();
        if !changed && self.outline.as_ref().is_some_and(|old| old.path == path) {
            return;
        }
        let text = front.editor.read(cx).text().clone();
        let assistant = self.assistant.clone();
        let request = assistant.update(cx, |assistant, _| assistant.symbols(&path, &text));
        let Some(request) = request else {
            self.outline = None;
            return;
        };
        // Until the answer comes, the names from before the change stay.
        let old = self.outline.take().filter(|old| old.path == path);
        let asked = cx.spawn(async move |this, cx| {
            let answer = request.await;
            this.update(cx, |this, cx| {
                match (&mut this.outline, answer) {
                    (Some(outline), Ok(symbols)) => {
                        outline.symbols = symbols;
                        cx.notify();
                    }
                    // clangd has ended. It is asked again after it started.
                    _ => this.outline = None,
                }
            })
            .ok();
        });
        self.outline = Some(Outline {
            path,
            symbols: old.map(|old| old.symbols).unwrap_or_default(),
            _asked: asked,
        });
    }

    /// The function in which the cursor is.
    pub(crate) fn current_function(&self, cx: &App) -> Option<&Symbol> {
        let path = self.front()?.path();
        let outline = self.outline.as_ref().filter(|one| one.path == path)?;
        names::around(&outline.symbols, self.cursor(cx)?.line)
    }

    fn needs_clangd(&self, window: &mut Window, cx: &mut Context<Self>) {
        let message = "This works in C and C++ files, with clangd. See Settings, Tools.";
        window.push_notification(Notification::info(message), cx);
    }

    /// The name at the cursor of the active file, and where it is.
    fn name_at_cursor(&self, cx: &App) -> Option<(String, usize)> {
        let editor = self.front()?.editor.read(cx);
        let (text, offset) = (editor.text().to_string(), editor.selected_range().start);
        let word = word_at(&text, offset);
        Some((text.get(word.clone())?.to_owned(), word.start)).filter(|(name, _)| !name.is_empty())
    }

    /// Lists all places that use the name at the cursor.
    pub(crate) fn find_uses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, offset)) = self.name_at_cursor(cx) else {
            return;
        };
        // The server has to know all changes that are not saved.
        self.send_all(cx);
        let document = &self.documents[self.active];
        let (path, text) = (document.path(), document.editor.read(cx).text().clone());
        if !self.assistant.read(cx).knows(&path) {
            return self.needs_clangd(window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let places = ask_about_all_files(
                &this,
                &name,
                |assistant| assistant.references(&path, &text, offset),
                |places| places.iter().map(|(path, _)| path.clone()).collect(),
                cx,
            )
            .await;
            this.update_in(cx, |this, window, cx| match places {
                Ok(places) => {
                    let open = this.open_texts(cx);
                    this.search.update(cx, |search, cx| {
                        search.show_uses(name, places, open, window, cx);
                    });
                    this.side = Side::Search;
                    this.set_mode(Mode::Edit, cx);
                }
                Err(error) => {
                    let message = format!("Cannot find the uses: {error}");
                    window.push_notification(error_note(message), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Lists the functions that call the one at the cursor, or the one around it.
    pub(crate) fn find_callers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_all(cx);
        let Some(document) = self.front() else {
            return;
        };
        let editor = document.editor.read(cx);
        let (path, text) = (document.path(), editor.text().clone());
        let row = editor.cursor_position().line;
        if !self.assistant.read(cx).knows(&path) {
            return self.needs_clangd(window, cx);
        }
        let named = self.name_at_cursor(cx).map(|(_, offset)| offset);
        cx.spawn_in(window, async move |this, cx| {
            let found = callers(&this, &path, &text, named, row, cx).await;
            this.update_in(cx, |this, window, cx| match found {
                Ok(Some((name, callers))) => {
                    let open = this.open_texts(cx);
                    this.search.update(cx, |search, cx| {
                        search.show_callers(name, callers, open, window, cx);
                    });
                    this.side = Side::Search;
                    this.set_mode(Mode::Edit, cx);
                }
                Ok(None) => {
                    let message = "Put the cursor into a function, or on its name.";
                    window.push_notification(Notification::info(message), cx);
                }
                Err(error) => {
                    let message = format!("Cannot find the callers: {error}");
                    window.push_notification(error_note(message), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The text of the open files, which can differ from the disk.
    fn open_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        let open = self.documents.iter();
        open.map(|d| (d.path(), d.editor.read(cx).value().to_string()))
            .collect()
    }

    /// Gives the name at the cursor another one, everywhere in the project.
    pub(crate) fn rename_symbol(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((old, offset)) = self.name_at_cursor(cx) else {
            return;
        };
        let path = self.documents[self.active].path();
        let view = cx.entity();
        dialogs::ask_value(
            format!("Rename {old}"),
            "Rename",
            &old.clone(),
            move |new, window, cx| {
                let letters = |c: char| c.is_alphanumeric() || c == '_';
                if new.is_empty() || !new.chars().all(letters) || new.starts_with(char::is_numeric)
                {
                    return Err("A name has only letters, numbers and _.".into());
                }
                if new != old {
                    view.update(cx, |this, cx| {
                        this.start_rename(&path, offset, old.clone(), new.into(), window, cx);
                    });
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn start_rename(
        &mut self,
        path: &Path,
        offset: usize,
        old: String,
        new: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_all(cx);
        let Some(document) = self.documents.iter().find(|d| d.is(path)) else {
            return;
        };
        let text = document.editor.read(cx).text().clone();
        if !self.assistant.read(cx).knows(path) {
            return self.needs_clangd(window, cx);
        }
        let path = path.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let edit = ask_about_all_files(
                &this,
                &old,
                |assistant| assistant.rename(&path, &text, offset, new.clone()),
                |edit| {
                    let files = language::edits_by_file(edit.clone().unwrap_or_default());
                    files.unwrap_or_default().into_keys().collect()
                },
                cx,
            )
            .await;
            this.update_in(cx, |this, window, cx| {
                let result = edit
                    .map_err(|error| error.to_string())
                    .and_then(|edit| this.replace_everywhere(edit, &old, window, cx));
                let message = match result {
                    Ok(message) => Notification::success(message),
                    Err(why) => error_note(format!(
                        "Nothing was renamed. {}.",
                        why.trim_end_matches('.')
                    )),
                };
                window.push_notification(message, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Changes open files in their editors, and others on disk. Checks all of
    /// them first, so that a name never changes only in some places.
    fn replace_everywhere(
        &mut self,
        edit: Option<WorkspaceEdit>,
        old: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let files = language::edits_by_file(edit.unwrap_or_default());
        let files = files.filter(|files| !files.is_empty());
        let files = files.ok_or("clangd knows no place for it")?;
        let folder = self.folder.clone().unwrap_or_default();
        let mut places = 0;
        let mut changes = Vec::new();
        for (path, edits) in files {
            let name = file_name(&path);
            // Somebody else's code, such as the headers of the compiler.
            if !path.starts_with(&folder) {
                return Err(format!(
                    "{name} uses it and does not belong to this project"
                ));
            }
            let (index, text) = self.current_text(&path, cx)?;
            let new = language::replace(&text, old, &edits)
                .ok_or_else(|| format!("{name} has changed since clangd has read it. Try again"))?;
            places += edits.len();
            changes.push(FileChange {
                path,
                index,
                edits,
                new,
            });
        }
        let count = changes.len();
        self.apply_changes(changes, window, cx)?;
        let files = if count == 1 {
            "in 1 file".to_owned()
        } else {
            format!("in {count} files")
        };
        Ok(match places {
            1 => format!("Renamed at 1 place {files}"),
            places => format!("Renamed at {places} places {files}"),
        })
    }

    /// Changes open files in their editors, and others on disk.
    fn apply_changes(
        &mut self,
        changes: Vec<FileChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        for change in changes {
            let FileChange {
                path,
                index,
                mut edits,
                new,
            } = change;
            let Some(index) = index else {
                files::write(&path, &new).map_err(|error| problem(&file_name(&path), &error))?;
                continue;
            };
            let document = &self.documents[index];
            let modified = document.modified;
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
            document.editor.update(cx, |editor, cx| {
                editor.apply_lsp_edits(&edits, window, cx);
            });
            // As the files that are not open. Other changes stay unsaved.
            if !modified {
                self.write(index, window, cx);
            }
        }
        self.send_all(cx);
        self.git.update(cx, |git, cx| git.refresh(cx));
        Ok(())
    }

    /// The text of a file, from its editor if it is open.
    fn current_text(&self, path: &Path, cx: &App) -> Result<(Option<usize>, String), String> {
        let index = self.documents.iter().position(|d| d.is(path));
        let text = match index {
            Some(index) => self.documents[index].editor.read(cx).value().to_string(),
            None => files::read(path).map_err(|error| problem(&file_name(path), &error))?,
        };
        Ok((index, text))
    }

    /// Replaces results of the search. Checks all of them first.
    fn replace_hits(
        &mut self,
        files: &[(PathBuf, Vec<(String, TextEdit)>)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let (mut places, mut changes) = (0, Vec::new());
        for (path, edits) in files {
            let (index, text) = self.current_text(path, cx)?;
            let each = edits.iter().map(|(old, edit)| (old.as_str(), edit));
            let new = language::replace_each(&text, each).ok_or_else(|| {
                let name = file_name(path);
                format!("{name} has changed since the search. Search again, then replace")
            })?;
            places += edits.len();
            changes.push(FileChange {
                path: path.clone(),
                index,
                edits: edits.iter().map(|(_, edit)| edit.clone()).collect(),
                new,
            });
        }
        self.apply_changes(changes, window, cx)?;
        self.share_unsaved(cx);
        self.search.update(cx, |search, cx| search.again(cx));
        let (places, files) = (count(places, "result"), count(files.len(), "file"));
        Ok(format!("Replaced {places} in {files}"))
    }

    fn ask_to_replace(&mut self, hits: &ReplaceHits, window: &mut Window, cx: &mut Context<Self>) {
        let files = hits.0.clone();
        let is_open = |path: &Path| self.documents.iter().any(|d| d.is(path));
        let closed = files.iter().filter(|(path, _)| !is_open(path)).count();
        let view = cx.entity();
        let replace = move |window: &mut Window, cx: &mut App| {
            let result = view.update(cx, |this, cx| this.replace_hits(&files, window, cx));
            let message = match result {
                Ok(message) => Notification::success(message),
                Err(why) => error_note(format!(
                    "Not everything was replaced. {}.",
                    why.trim_end_matches('.')
                )),
            };
            window.push_notification(message, cx);
        };
        // Open files have their own Undo.
        if closed == 0 {
            return replace(window, cx);
        }
        let mut edits = hits.0.iter().flat_map(|(_, edits)| edits);
        let (title, button) = if edits.all(|(_, edit)| edit.new_text.is_empty()) {
            ("Remove the results?", "Remove")
        } else {
            ("Replace the results?", "Replace")
        };
        let headline = match closed {
            1 => "1 file changes without Undo".to_owned(),
            n => format!("{n} files change without Undo"),
        };
        Question::new(title)
            .note(
                Tone::Warning,
                headline,
                "They are not open, so they are changed on the disk.",
            )
            .ask(vec![(button, Box::new(replace))], window, cx);
    }

    /// The search reads other files from the disk.
    fn share_unsaved(&self, cx: &mut Context<Self>) {
        let unsaved = self.documents.iter().filter(|document| document.modified);
        let texts = unsaved.map(|d| (d.path(), d.editor.read(cx).text().clone()));
        let texts = texts.collect();
        self.search
            .update(cx, |search, _| search.set_unsaved(texts));
    }

    pub(crate) fn replace_in_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_project(window, cx);
        self.search
            .update(cx, |search, cx| search.set_replacing(true, window, cx));
    }

    pub(crate) fn search_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self
            .documents
            .get(self.active)
            .map(|document| {
                let editor = document.editor.read(cx);
                let range = editor.selected_range();
                editor.text().slice(range).to_string()
            })
            .unwrap_or_default();
        self.mode = Mode::Edit;
        self.side = Side::Search;
        self.share_unsaved(cx);
        self.search
            .update(cx, |search, cx| search.focus(selected, window, cx));
        cx.notify();
    }

    // Debugging

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.update_halted_line(cx);
        cx.notify();
    }

    /// The main button: starts debugging, then runs or halts the program.
    pub fn run_or_halt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.session.read(cx).state() {
            State::Disconnected => return self.start_debugging(window, cx),
            State::Busy { .. } => return,
            State::Running => self.session.update(cx, |session, cx| session.halt(cx)),
            State::Halted(_) => self.session.update(cx, |session, cx| session.run(cx)),
        }
        self.set_mode(Mode::Debug, cx);
    }

    /// Builds the project, writes it to the chip and stops at `main`.
    pub fn start_debugging(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ready(window, cx) && self.save_all(window, cx) {
            self.session.update(cx, |session, cx| session.debug(cx));
        }
    }

    /// Writes the program to the chip and starts it, without debugging.
    pub fn write_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ready(window, cx) && self.save_all(window, cx) {
            self.session.update(cx, |session, cx| {
                session.build(Session::write_program, cx);
            });
            self.show_lower(Lower::Output, cx);
        }
    }

    /// Shows a panel below the text, or in the same place while debugging.
    fn show_lower(&mut self, lower: Lower, cx: &mut Context<Self>) {
        if self.mode == Mode::Edit {
            self.select_lower(lower, cx);
        } else {
            let tab = match lower {
                Lower::Serial => Tab::Serial,
                Lower::Terminal => Tab::Shell,
                _ => Tab::Output,
            };
            self.bottom.update(cx, |bottom, cx| bottom.select(tab, cx));
        }
        cx.notify();
    }

    pub(crate) fn select_lower(&mut self, lower: Lower, cx: &mut Context<Self>) {
        self.lower = lower;
        if lower == Lower::Serial {
            self.serial.update(cx, SerialView::load_ports);
        }
        if lower == Lower::Terminal {
            self.shell.update(cx, ShellView::open);
        }
        cx.notify();
    }

    /// Shows the terminal with the cursor in it. From there, back to the file.
    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder.is_none() {
            let message = "Open a project first. The terminal starts in its folder.";
            return window.push_notification(Notification::info(message), cx);
        }
        if self.shell.read(cx).is_focused(window) {
            if self.mode == Mode::Edit {
                self.lower = Lower::Closed;
            }
            self.focus_front(window, cx);
            return cx.notify();
        }
        self.show_lower(Lower::Terminal, cx);
        self.shell.update(cx, |shell, cx| shell.focus(window, cx));
    }

    pub fn show_serial(&mut self, cx: &mut Context<Self>) {
        self.show_lower(Lower::Serial, cx);
    }

    /// Connects to the chip without changing its program.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ready(window, cx) {
            self.session
                .update(cx, |session, cx| session.connect(false, cx));
        }
    }

    /// Asks where to keep everything that is known about the halted chip.
    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let answer = cx.prompt_for_new_path(&folder, Some("state.bwstate"));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(file))) = answer.await {
                this.update(cx, |this, cx| {
                    let session = &this.session;
                    session.update(cx, |session, cx| session.save_state(file, cx));
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn open_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(window, cx) {
            return;
        }
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut files))) = answer.await
                && let Some(file) = files.pop()
            {
                this.update(cx, |this, cx| {
                    let session = &this.session;
                    session.update(cx, |session, cx| session.open_state(file, cx));
                })
                .ok();
            }
        })
        .detach();
    }

    /// Whether there is a project with a chip. If not, helps to get there.
    pub(crate) fn is_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let project = self.project.read(cx);
        let ready = project.folder().is_some() && project.get().has_target();
        if !ready {
            self.open_guide(window, cx);
        }
        ready
    }

    pub fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder.is_some() && self.save_all(window, cx) {
            self.session
                .update(cx, |session, cx| session.build(|_, _| {}, cx));
            self.show_lower(Lower::Output, cx);
        }
    }

    /// Reads the size of the built program, without holding up the window.
    fn read_size(&mut self, show: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let root = folder.clone();
        let report = cx.background_executor().spawn(async move {
            let report = project::size::for_project(&root)?;
            // Without Git or an earlier build there is nothing to compare.
            let cost = versions::cost(&root, &report).ok().flatten();
            Ok::<_, String>((report, cost))
        });
        cx.spawn_in(window, async move |this, cx| {
            let report = report.await;
            this.update_in(cx, |this, window, cx| {
                if this.folder.as_ref() != Some(&folder) {
                    return;
                }
                match report {
                    Ok((report, cost)) => {
                        let sizes = size_view::Sizes::after(this.size.take(), report, cost);
                        this.size = Some(sizes.clone());
                        if show && !window.has_active_dialog(cx) {
                            size_view::open(sizes, folder, window, cx);
                        }
                    }
                    Err(why) => {
                        this.size = None;
                        if show {
                            window.push_notification(error_note(why), cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn show_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_size(true, window, cx);
    }

    /// Reads something about the project in the background, then opens a dialog
    /// with it, unless the user did something else in the meantime.
    fn open_with<T: Send + 'static>(
        &mut self,
        read: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
        open: impl FnOnce(&mut Self, PathBuf, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let root = folder.clone();
        let result = cx.background_executor().spawn(async move { read(&root) });
        cx.spawn_in(window, async move |this, cx| {
            let result = result.await;
            this.update_in(cx, |this, window, cx| {
                if this.folder.as_ref() != Some(&folder) || window.has_active_dialog(cx) {
                    return;
                }
                match result {
                    Ok(value) => open(this, folder, value, window, cx),
                    Err(why) => window.push_notification(error_note(why), cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn show_build_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_with(
            client::build_plan::for_project,
            |this, folder, plan, window, cx| {
                let path = this.front().map(|d| d.path());
                let current = path.as_deref().and_then(|p| p.strip_prefix(&folder).ok());
                let current = current.map(|p| p.display().to_string());
                plan_view::open(plan, current.as_deref(), window, cx);
            },
            window,
            cx,
        );
    }

    pub fn export_firmware(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_with(
            project::export::Image::for_project,
            |_, folder, image, window, cx| {
                export_view::open(folder, image, window, cx);
            },
            window,
            cx,
        );
    }

    /// Whether a file, seen from the project folder, is open with other text.
    pub(crate) fn has_unsaved(&self, file: &str) -> bool {
        let Some(path) = self.folder.as_ref().map(|folder| folder.join(file)) else {
            return false;
        };
        let mut open = self.documents.iter();
        open.any(|document| document.modified && document.is(&path))
    }

    pub fn show_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if project::system(&folder) != project::System::Zephyr {
            // Those of CMake stand there.
            self.open_settings(crate::preferences::Page::Build, window, cx);
            return;
        }
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            profiles_view::open(&view, window, cx);
        });
    }

    pub fn show_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if project::system(&folder) != project::System::Zephyr {
            let message = "Only projects of Zephyr build several programs at once. Export \
                           Firmware shows the files of this one.";
            window.push_notification(Notification::info(message), cx);
            return;
        }
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            crate::images_view::open(&view, window, cx);
        });
    }

    pub fn update_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if project::system(&folder) != project::System::Zephyr {
            let message = "Only devices with a program of Zephyr are updated this way so far.";
            window.push_notification(Notification::info(message), cx);
            return;
        }
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            let known = view.read(cx).device.clone();
            let device = known.unwrap_or_else(|| crate::device_view::new(&view, cx));
            view.update(cx, |this, _| this.device = Some(device.clone()));
            crate::device_view::open(&device, window, cx);
        });
    }

    pub fn show_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if project::system(&folder) != project::System::Zephyr {
            let message = "Only the tests of Zephyr projects run here so far.";
            window.push_notification(Notification::info(message), cx);
            return;
        }
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            let known = view.read(cx).tests.clone();
            let tests = known.unwrap_or_else(|| crate::tests_view::new(&view, cx));
            view.update(cx, |this, _| this.tests = Some(tests.clone()));
            crate::tests_view::open(&tests, window, cx);
        });
    }

    pub fn show_devices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if project::system(&folder) != project::System::Zephyr {
            let message = "Only projects of Zephyr describe their devices. In others, the \
                           program sets up the pins itself.";
            window.push_notification(Notification::info(message), cx);
            return;
        }
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            devices_view::open(&view, window, cx);
        });
    }

    pub fn create_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let is_zephyr = |f: &PathBuf| project::system(f) == project::System::Zephyr;
        let Some(folder) = folder.filter(is_zephyr) else {
            let message = "Only projects of Zephyr have boards. Create one with New project.";
            window.push_notification(Notification::info(message), cx);
            return;
        };
        let current = self.project.read(cx).get().target.board.clone();
        let view = cx.entity();
        window.defer(cx, move |window, cx| {
            let on_created = move |_, window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| {
                    this.project.update(cx, |project, cx| project.reload(cx));
                    this.refresh(window, cx);
                });
            };
            crate::own_board::open(folder, current, on_created, window, cx);
        });
    }

    /// The editor for the memory regions of the linker script.
    pub fn show_memory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let system = project::system(&folder);
        if system == project::System::Zephyr {
            let view = cx.entity();
            window.defer(cx, move |window, cx| {
                partitions_view::open(&view, window, cx);
            });
            return;
        }
        let script = project::linker::script(&folder).filter(|_| system == project::System::Other);
        let Some(path) = script else {
            let message = match system {
                project::System::EspIdf => {
                    "ESP-IDF arranges the memory itself. The flash is divided in the partition \
                     table, which Project settings → Options chooses."
                }
                _ => "No linker script with memory regions was found in this project.",
            };
            window.push_notification(Notification::info(message), cx);
            return;
        };
        if self.open(path, window, cx)
            && let Some(document) = self.front()
        {
            crate::preview::show(document, window, cx);
        }
    }

    /// Zephyr and ESP-IDF describe their options themselves. Those of other
    /// projects are lines of CMakeLists.txt, so that is what opens.
    pub fn show_build_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let system = project::system(&folder);
        if system.has_options() {
            let view = cx.entity();
            window.defer(cx, move |window, cx| {
                config_view::open(&view, system, window, cx);
            });
            return;
        }
        let path = folder.join("CMakeLists.txt");
        if !path.is_file() {
            let message =
                "This project has no CMakeLists.txt. Change its options in its own build files.";
            window.push_notification(Notification::info(message), cx);
        } else if self.open(path, window, cx)
            && let Some(document) = self.front()
        {
            crate::preview::show(document, window, cx);
        }
    }

    pub fn step(&mut self, kind: StepKind, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.step(kind, cx));
    }

    pub fn run_to_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.front() else {
            return;
        };
        let line = document.editor.read(cx).cursor_position().line + 1;
        let path = document.path();
        self.session
            .update(cx, |session, cx| session.run_to(path, line, cx));
    }

    /// Follows the selected text, or the word at the cursor.
    /// The selected text, or the variable at the cursor.
    fn selected_expression(&self, cx: &App) -> Option<String> {
        let document = self.front()?;
        let editor = document.editor.read(cx);
        let (text, range) = (editor.text().to_string(), editor.selected_range());
        Some(if range.is_empty() {
            expression_at(&text, range.start).to_owned()
        } else {
            text[range].to_owned()
        })
    }

    pub fn watch_selection(&mut self, cx: &mut Context<Self>) {
        let Some(expression) = self.selected_expression(cx) else {
            return;
        };
        self.session
            .update(cx, |session, cx| session.add_watch(&expression, cx));
    }

    /// Asks for the variable whose use stops the program.
    pub fn stop_at_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let expression = self.selected_expression(cx).unwrap_or_default();
        let suggestion = api::Watchpoint {
            expression,
            ..Default::default()
        };
        rules::edit_variable(&self.breakpoints, Some(suggestion), window, cx);
    }

    fn session_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let SessionEvent::Built(_) = event {
            // Only now clangd can know the headers, also if the build failed.
            self.refresh(window, cx);
            self.assistant
                .update(cx, |assistant, cx| assistant.built(cx));
        }
        /// The last thing that went wrong with the chip or the build.
        struct SessionFailure;
        match event {
            SessionEvent::Failed(why) => {
                let note = error_note(why.clone()).id::<SessionFailure>();
                window.push_notification(note, cx);
            }
            // The next attempt worked, so the reason for the last one is old. An
            // attempt that failed also changes the place, as nothing is connected.
            SessionEvent::Place if !self.session.read(cx).is_connected() => {}
            SessionEvent::Place | SessionEvent::Written => {
                window.remove_notification::<SessionFailure>(cx);
            }
            _ => {}
        }
        match event {
            SessionEvent::Failed(_) => {}
            SessionEvent::Locked => self.ask_to_unlock(window, cx),
            SessionEvent::Built(report) if report.success => {
                self.analysis.leave_out_changed();
                self.read_size(false, window, cx);
            }
            SessionEvent::Written => {
                if self.session.read(cx).is_esp(cx) {
                    self.show_lower(Lower::Serial, cx);
                } else {
                    let done = "The program is on the chip and runs";
                    window.push_notification(Notification::success(done), cx);
                }
            }
            SessionEvent::Built(report) => {
                self.lower = if report.problems.is_empty() {
                    Lower::Output
                } else {
                    Lower::Problems
                };
                self.set_mode(Mode::Edit, cx);
                self.look_for_needs(window, cx);
                let first = report.problems.iter().find(|problem| problem.error);
                if let Some(problem) = first {
                    let (path, problem) = problems::from_build(problem);
                    if path.is_file() {
                        self.open_at(path, problem.range.start, 0, window, cx);
                    }
                }
            }
            SessionEvent::Place => {
                // Nobody asked for the debugger to write a program.
                let debugs = match self.session.read(cx).state() {
                    State::Disconnected => false,
                    State::Busy { debugs, .. } => *debugs,
                    State::Running | State::Halted(_) => true,
                };
                if debugs {
                    self.mode = Mode::Debug;
                }
                self.show_halted_line(window, cx);
            }
        }
    }

    /// The file here that the program was made from. A program from another
    /// computer has other folders, so the end of the path decides then.
    fn find_source(&self, file: &Path) -> Option<PathBuf> {
        if file.is_file() {
            return Some(dunce::canonicalize(file).unwrap_or_else(|_| file.to_owned()));
        }
        let common = |path: &Path| {
            let parts = path.components().rev().zip(file.components().rev());
            parts.take_while(|(a, b)| a == b).count()
        };
        let files = self.all_files.iter();
        let best = files.max_by_key(|path| common(path))?;
        (common(best) > 0).then(|| best.clone())
    }

    /// Where the program stands, as a file here and its row.
    fn halted_place(&self, cx: &App) -> Option<(PathBuf, usize)> {
        let place = self.session.read(cx).place()?;
        let row = (place.line as usize).checked_sub(1)?;
        Some((self.find_source(&place.file)?, row))
    }

    /// Brings the source line where the program stands into view.
    fn show_halted_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((path, row)) = self.halted_place(cx)
            && self.open(path, window, cx)
            && let Some(document) = self.front()
        {
            document.show(Position::new(row as u32, 0), 0, window, cx);
            // The panels of the debugger can take a part of the editor, which it
            // knows only after the next picture.
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |this, _, cx| this.keep_halted_line_in_view(cx));
            });
        }
        self.update_halted_line(cx);
        cx.notify();
    }

    fn keep_halted_line_in_view(&self, cx: &mut Context<Self>) {
        if let Some((path, row)) = self.halted_place(cx)
            && let Some(document) = self.front().filter(|document| document.is(&path))
        {
            document.bring_into_view(row, cx);
        }
    }

    fn update_halted_line(&mut self, cx: &mut Context<Self>) {
        let place = self.halted_place(cx);
        for document in &self.documents {
            let row = place
                .as_ref()
                .filter(|(path, _)| self.mode == Mode::Debug && document.is(path))
                .map(|(_, row)| *row);
            document.set_halted(row, cx);
        }
    }

    pub fn toggle_breakpoint(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(document) = self.front() else {
            return;
        };
        let path = document.path();
        self.breakpoints.update(cx, |breakpoints, cx| {
            breakpoints.toggle(&path, row);
            cx.notify();
        });
    }

    pub fn edit_breakpoint(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.front() {
            rules::edit_line(&self.breakpoints, &document.path(), row, window, cx);
        }
    }

    pub(crate) fn cursor(&self, cx: &App) -> Option<Position> {
        let document = self.front()?;
        Some(document.editor.read(cx).cursor_position())
    }
}

/// Opens the places clangd names in our own tabs.
fn show_document(cx: &mut Context<Workbench>) -> ShowDocumentHandler {
    let view = cx.weak_entity();
    Rc::new(
        move |params: &ShowDocumentParams, window: &mut Window, cx: &mut App| {
            let Some(path) = uri_to_path(&params.uri) else {
                return false;
            };
            let range = params.selection.unwrap_or_default();
            let length = if range.start.line == range.end.line {
                range.end.character - range.start.character
            } else {
                0
            };
            let view = view.clone();
            // The editor that asks is still busy.
            window.defer(cx, move |window, cx| {
                view.update(cx, |this, cx| {
                    this.open_at(path, range.start, length, window, cx);
                })
                .ok();
            });
            true
        },
    )
}

/// The variable around a position, with the structures that it belongs to.
fn expression_at(text: &str, position: usize) -> &str {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let end = text[position..]
        .find(|c| !word(c))
        .map_or(text.len(), |length| position + length);
    let part = |c: char| word(c) || matches!(c, '.' | '[' | ']');
    let start = text[..position].rfind(|c| !part(c)).map_or(0, |at| {
        at + text[at..].chars().next().map_or(1, char::len_utf8)
    });
    text[start..end].trim_matches(['.', '[', ']'])
}

/// Asks clangd about a name. It knows only the open files and those that a
/// build has named, so it has to read the others that contain the name first.
async fn ask_about_all_files<T, F: Future<Output = gpui_kit::Result<T>>>(
    workbench: &WeakEntity<Workbench>,
    name: &str,
    ask: impl Fn(&mut Assistant) -> Option<F>,
    files_of: impl Fn(&T) -> HashSet<PathBuf>,
    cx: &mut AsyncWindowContext,
) -> Result<T, String> {
    /// Reading takes time, and more files mean a common name.
    const MOST_FILES: usize = 60;
    let gone = || "clangd has ended".to_owned();
    let assistant = workbench.read_with(cx, |this, _| this.assistant.clone());
    let assistant = assistant.map_err(|_| gone())?;
    let request = assistant.update(cx, |assistant, _| ask(assistant));
    let answer = request.ok_or_else(gone)?.await;
    let answer = answer.map_err(|error| error.to_string())?;

    let all = workbench.read_with(cx, |this, _| this.all_files.to_vec());
    let (known, name) = (files_of(&answer), name.to_owned());
    let unknown = cx.background_executor().spawn(async move {
        let files = all.unwrap_or_default().into_iter();
        let files: Vec<_> = files.filter(|path| !known.contains(path)).collect();
        search::files_with_name(&files, &name)
    });
    let mut unknown = unknown.await;
    unknown.truncate(MOST_FILES);
    if unknown.is_empty() {
        return Ok(answer);
    }
    let reads = assistant.update(cx, |assistant, _| assistant.visit(unknown));
    reads.await;
    let request = assistant.update(cx, |assistant, _| ask(assistant));
    let answer = match request {
        Some(request) => request.await.map_err(|error| error.to_string()),
        None => Err(gone()),
    };
    assistant.update(cx, Assistant::leave);
    answer
}

/// The name of a function, and who calls it: the one named at `named`, or else
/// the one around the line. `None` if there is neither.
async fn callers(
    workbench: &WeakEntity<Workbench>,
    path: &Path,
    text: &Rope,
    named: Option<usize>,
    row: u32,
    cx: &mut AsyncWindowContext,
) -> Result<Option<(String, Vec<Caller>)>, String> {
    let gone = || "clangd has ended".to_owned();
    let assistant = workbench.read_with(cx, |this, _| this.assistant.clone());
    let assistant = assistant.map_err(|_| gone())?;
    let mut function = None;
    if let Some(offset) = named {
        let request = assistant.update(cx, |all, _| all.function_at(path, text, offset));
        let answer = request.ok_or_else(gone)?.await;
        function = answer.map_err(|error| error.to_string())?;
    }
    if function.is_none() {
        let request = assistant.update(cx, |all, _| all.symbols(path, text));
        let answer = request.ok_or_else(gone)?.await;
        let symbols = answer.map_err(|error| error.to_string())?;
        let Some(around) = names::around(&symbols, row) else {
            return Ok(None);
        };
        let offset = text.position_to_offset(&around.start);
        let request = assistant.update(cx, |all, _| all.function_at(path, text, offset));
        let answer = request.ok_or_else(gone)?.await;
        function = answer.map_err(|error| error.to_string())?;
    }
    let Some(function) = function else {
        return Ok(None);
    };
    let all = ask_about_all_files(
        workbench,
        &function.name,
        |assistant| assistant.callers(&function),
        |all| all.iter().map(|one| one.path.clone()).collect(),
        cx,
    )
    .await?;
    Ok(Some((function.name, all)))
}

/// The name around a position, in bytes.
fn word_at(text: &str, position: usize) -> std::ops::Range<usize> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let end = text[position..].find(|c| !word(c));
    let before = text[..position].trim_end_matches(word);
    before.len()..end.map_or(text.len(), |length| position + length)
}

fn problem(name: &str, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            format!("{name} already exists. Choose another name.")
        }
        _ => format!("{name}: {}", storage::explain(error)),
    }
}

#[cfg(test)]
#[path = "workbench_tests.rs"]
pub(crate) mod tests;
