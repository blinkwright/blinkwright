//! Main window: the open project, its files and the debug session.
//!
//! This file holds the state and what the commands do. `layout` draws it.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use api::{State, StepKind};
use gpui_kit::{
    component::{
        WindowExt as _,
        input::{InputEditsEvent, InputEvent, Position, ShowDocumentHandler},
        notification::Notification,
        tree::{TreeItem, TreeState},
    },
    *,
};
use language::{lsp_types::ShowDocumentParams, uri_to_path};
use settings::History;

use crate::{
    COMMANDS, OpenFolder,
    assistant::{Assistant, ProblemsChanged},
    breakpoints::Breakpoints,
    debug::{BottomPanel, Inspector, Session, SessionEvent, ShowLine, Tab, rules},
    dialogs,
    document::Document,
    files::{self, Entry},
    palette::{self, file_name},
    preferences::{self, GuideCallbacks, Page, Preferences},
    problems,
    project_file::{ProjectFile, ProjectProblem},
    search::{OpenHit, SearchPanel},
};

const SEND_AFTER: Duration = Duration::from_millis(150);
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// Files opened with a new project, if they exist.
const FIRST_FILES: [&str; 3] = ["src/main.c", "Core/Src/main.c", "main.c"];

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
}

/// What is open below the editor while editing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lower {
    Closed,
    Problems,
    Output,
}

pub struct Workbench {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) history: History,
    history_path: Option<PathBuf>,
    pub(crate) files: Entity<TreeState>,
    tree_items: Vec<TreeItem>,
    all_files: Rc<Vec<PathBuf>>,
    scan: Task<()>,
    pub(crate) documents: Vec<Document>,
    pub(crate) active: usize,
    /// Places left by jumping to another one.
    visited: Vec<(PathBuf, Position)>,
    pub(crate) mode: Mode,
    pub(crate) side: Side,
    pub(crate) lower: Lower,
    pub(crate) project: Entity<ProjectFile>,
    pub(crate) assistant: Entity<Assistant>,
    pub(crate) search: Entity<SearchPanel>,
    pub(crate) breakpoints: Entity<Breakpoints>,
    pub(crate) session: Entity<Session>,
    pub(crate) inspector: Entity<Inspector>,
    pub(crate) bottom: Entity<BottomPanel>,
    pub(crate) focus: FocusHandle,
    /// The user has decided about the unsaved files.
    may_close: bool,
    _subscriptions: Vec<Subscription>,
}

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
        let assistant = cx.new(|_| Assistant::new());
        let search = cx.new(|cx| SearchPanel::new(window, cx));
        let inspector = cx.new(|cx| Inspector::new(session.clone(), window, cx));
        let mut subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&session, window, |this, _, event, window, cx| {
                this.session_event(event, window, cx);
            }),
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &project,
                window,
                |_, _, ProjectProblem(problem), window, cx| {
                    window.push_notification(Notification::error(problem.clone()), cx);
                },
            ),
            cx.observe(&breakpoints, |this, _, cx| {
                for document in &this.documents {
                    document.repaint(cx);
                }
                cx.notify();
            }),
            cx.observe(&assistant, |_, _, cx| cx.notify()),
            cx.subscribe(&assistant, |this, _, ProblemsChanged(path), cx| {
                this.update_problems(path, cx);
            }),
            cx.subscribe_in(&search, window, |this, _, hit: &OpenHit, window, cx| {
                this.open_at(hit.path.clone(), hit.start, hit.length, window, cx);
            }),
            cx.subscribe_in(
                &inspector,
                window,
                |this, _, line: &ShowLine, window, cx| {
                    let start = Position::new(line.row as u32, 0);
                    this.open_at(line.path.clone(), start, 0, window, cx);
                },
            ),
            cx.observe_global_in::<Preferences>(window, Self::settings_changed),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.refresh(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                preferences::apply_theme(window, cx);
            }),
        ];
        let bottom = cx.new(|cx| BottomPanel::new(session.clone(), window, cx));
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
        let mut this = Self {
            folder: None,
            history: history_path
                .as_deref()
                .map(History::load)
                .unwrap_or_default(),
            history_path,
            files: cx.new(|cx| TreeState::new(cx)),
            tree_items: Vec::new(),
            all_files: Rc::default(),
            scan: Task::ready(()),
            documents: Vec::new(),
            active: 0,
            visited: Vec::new(),
            mode: Mode::Edit,
            side: Side::Files,
            lower: Lower::Closed,
            project,
            assistant,
            search,
            bottom,
            breakpoints,
            session,
            inspector,
            focus: cx.focus_handle(),
            may_close: false,
            _subscriptions: subscriptions,
        };
        this.focus.focus(window, cx);
        if let Some(problem) = cx.global_mut::<Preferences>().problem.take() {
            // The notification layer exists only after the window is complete.
            window.defer(cx, move |window, cx| {
                window.push_notification(Notification::warning(problem).autohide(false), cx);
            });
        }
        if let Some(folder) = folder.or_else(|| this.last_folder()) {
            this.set_folder(folder, window, cx);
        } else if this.history_path.is_some() {
            // The first start. The dialog layer exists only later.
            cx.defer_in(window, |this, window, cx| this.open_guide(window, cx));
        }
        this
    }

    fn last_folder(&self) -> Option<PathBuf> {
        self.history
            .folders
            .first()
            .filter(|folder| folder.is_dir())
            .cloned()
    }

    // Project

    fn set_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let folder = folder.canonicalize().unwrap_or(folder);
        self.history.add_folder(folder.clone());
        if let Some(path) = &self.history_path {
            // Only the list of recent folders would be lost.
            self.history.save(path).ok();
        }
        self.documents.clear();
        self.active = 0;
        self.visited.clear();
        self.breakpoints
            .update(cx, |breakpoints, _| breakpoints.reset());
        self.project
            .update(cx, |project, cx| project.open(&folder, cx));
        self.assistant
            .update(cx, |assistant, cx| assistant.start(&folder, cx));
        self.folder = Some(folder.clone());
        for start in FIRST_FILES {
            let path = folder.join(start);
            if path.is_file() {
                self.open(path, window, cx);
                break;
            }
        }
        self.read_folder(HashSet::new(), true, cx);
        self.offer_guide(window, cx);
        cx.notify();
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
        if !self.history.without_guide.contains(&folder) {
            self.history.without_guide.push(folder);
        }
        if let Some(path) = &self.history_path {
            self.history.save(path).ok();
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
            async move { files::scan(&folder) }
        });
        self.scan = cx.spawn(async move |this, cx| {
            let entries = scanned.await;
            this.update(cx, |this, cx| {
                this.show_files(folder, &entries, expanded, first, cx);
            })
            .ok();
        });
    }

    fn show_files(
        &mut self,
        folder: PathBuf,
        entries: &[Entry],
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
        let items = self.tree_items.clone();
        self.files.update(cx, |tree, cx| tree.set_items(items, cx));
        let all = files::flatten(entries);
        self.search
            .update(cx, |search, _| search.set_files(folder, all.clone()));
        self.all_files = Rc::new(all);
        cx.notify();
    }

    /// Follows changes by other programs, for example Git or CubeMX.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.read_folder(HashSet::new(), false, cx);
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
        self.ask_about_changes(
            self.modified(),
            move |this, window, cx| this.set_folder(folder.clone(), window, cx),
            window,
            cx,
        );
    }

    // Documents

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(index) = self.documents.iter().position(|d| d.is(&path)) {
            self.active = index;
            cx.notify();
            return true;
        }
        let text = match files::read(&path) {
            Ok(text) => text,
            Err(error) => {
                let message = format!("Cannot open {}: {error}", file_name(&path));
                window.push_notification(Notification::error(message), cx);
                return false;
            }
        };
        let document = Document::new(
            path,
            text,
            self.breakpoints.clone(),
            self.assistant.clone(),
            show_document(cx),
            window,
            cx,
        );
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
        self.send_all(cx);
        self.update_halted_line(cx);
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
        if let Some(document) = self.documents.get(self.active) {
            let position = document.editor.read(cx).cursor_position();
            self.visited.push((document.path(), position));
        }
        self.show(path, start, length, window, cx);
    }

    fn show(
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
        if let Some((path, position)) = self.visited.pop() {
            self.show(path, position, 0, window, cx);
        }
    }

    /// After each change: marks the tab, and later saves and tells clangd.
    fn typed(&mut self, editor: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self
            .documents
            .iter_mut()
            .find(|d| d.editor.entity_id() == editor)
        else {
            return;
        };
        document.modified = document.editor.read(cx).value() != document.saved_text;
        let save = document.modified && preferences::get(cx).editor.save_automatically;
        document.after_typing = Some(cx.spawn_in(window, async move |this, cx| {
            let timer = |time| cx.background_executor().timer(time);
            timer(SEND_AFTER).await;
            this.update(cx, |this, cx| this.send_all(cx)).ok();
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
        cx.notify();
    }

    pub(crate) fn send_all(&mut self, cx: &mut Context<Self>) {
        for document in &self.documents {
            let text = document.editor.read(cx).text().clone();
            let path = document.path();
            self.assistant
                .update(cx, |assistant, _| assistant.sync(&path, &text));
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
        let Some(document) = self.documents.get(self.active) else {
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
            let message = format!("Cannot save {}: {error}", document.name());
            window.push_notification(Notification::error(message), cx);
            return false;
        }
        document.saved_text = text;
        document.modified = false;
        self.assistant
            .update(cx, |assistant, _| assistant.saved(&path));
        cx.notify();
        true
    }

    /// Formats the active file, and then saves it if asked to.
    pub(crate) fn format(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(self.active) else {
            return;
        };
        let path = document.path();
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
                        window.push_notification(Notification::error(message), cx);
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

    pub(crate) fn switch_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(self.active) else {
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

    fn modified(&self) -> Vec<usize> {
        (0..self.documents.len())
            .filter(|&index| self.documents[index].modified)
            .collect()
    }

    /// Runs `then` at once, or after the user decided about unsaved files.
    fn ask_about_changes(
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

    /// Closes a file, or all files of a folder, without a question.
    fn drop_documents(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.documents.get(self.active).map(Document::path);
        let mut closed = Vec::new();
        self.documents.retain(|document| {
            let keep = !document.path().starts_with(path);
            if !keep {
                closed.push(document.path());
            }
            keep
        });
        for path in closed {
            self.assistant
                .update(cx, |assistant, cx| assistant.close(&path, cx));
        }
        self.active = active
            .and_then(|path| self.documents.iter().position(|d| d.is(&path)))
            .unwrap_or_else(|| self.active.min(self.documents.len().saturating_sub(1)));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Answers whether the window may close now.
    pub fn window_may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let modified = self.modified();
        if self.may_close || modified.is_empty() {
            self.session.update(cx, |session, _| session.close());
            return true;
        }
        self.ask_about_changes(
            modified,
            |this, window, cx| {
                this.may_close = true;
                this.session.update(cx, |session, _| session.close());
                window.remove_window();
            },
            window,
            cx,
        );
        false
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
                files::create(&path).map_err(|error| explain(name, &error))?;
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
                std::fs::create_dir_all(&path).map_err(|error| explain(name, &error))?;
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
                files::rename(&old, &new).map_err(|error| explain(name, &error))?;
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
        for (path, _) in &mut self.visited {
            if let Some(new_path) = moved(path) {
                *path = new_path;
            }
        }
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
        let description = if unsaved {
            format!("{name} has unsaved changes, which will be lost.")
        } else {
            format!("{name} can be restored from the trash.")
        };
        dialogs::confirm(
            "Move to the trash?",
            description,
            "Move to trash",
            move |window, cx| {
                if let Err(error) = files::move_to_trash(&path) {
                    let message = format!("Cannot delete {}: {error}", file_name(&path));
                    window.push_notification(Notification::error(message), cx);
                    return;
                }
                view.update(cx, |this, cx| {
                    this.drop_documents(&path, window, cx);
                    this.breakpoints
                        .update(cx, |breakpoints, _| breakpoints.removed(&path));
                    this.read_folder(HashSet::new(), false, cx);
                });
            },
            window,
            cx,
        );
    }

    // Finding

    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        palette::open(
            self.folder.clone().unwrap_or_default(),
            self.all_files.clone(),
            COMMANDS,
            move |path, window, cx| {
                view.update(cx, |this, cx| {
                    if this.open(path.to_owned(), window, cx) {
                        let editor = this.documents[this.active].editor.clone();
                        editor.update(cx, |editor, cx| editor.focus(window, cx));
                    }
                });
            },
            window,
            cx,
        );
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

    /// Connects to the chip without changing its program.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ready(window, cx) {
            self.session
                .update(cx, |session, cx| session.connect(false, cx));
        }
    }

    /// Whether there is a project with a chip. If not, helps to get there.
    fn is_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let project = self.project.read(cx);
        let ready = project.folder().is_some() && !project.get().target.chip.is_empty();
        if !ready {
            self.open_guide(window, cx);
        }
        ready
    }

    pub fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder.is_some() && self.save_all(window, cx) {
            self.session
                .update(cx, |session, cx| session.build(|_, _| {}, cx));
            if self.mode == Mode::Edit {
                self.lower = Lower::Output;
            } else {
                self.bottom
                    .update(cx, |bottom, cx| bottom.select(Tab::Output, cx));
            }
            cx.notify();
        }
    }

    pub fn step(&mut self, kind: StepKind, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.step(kind, cx));
    }

    pub fn run_to_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(self.active) else {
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
        let document = self.documents.get(self.active)?;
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
        match event {
            SessionEvent::Failed(why) => {
                window.push_notification(Notification::error(why.clone()), cx);
            }
            SessionEvent::Built(report) if report.success => {}
            SessionEvent::Built(report) => {
                self.lower = if report.problems.is_empty() {
                    Lower::Output
                } else {
                    Lower::Problems
                };
                self.set_mode(Mode::Edit, cx);
                let first = report.problems.iter().find(|problem| problem.error);
                if let Some(problem) = first {
                    let (path, problem) = problems::from_build(problem);
                    if path.is_file() {
                        self.open_at(path, problem.range.start, 0, window, cx);
                    }
                }
            }
            SessionEvent::Place => {
                if *self.session.read(cx).state() != State::Disconnected {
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
            return Some(file.canonicalize().unwrap_or_else(|_| file.to_owned()));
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
            && let Some(document) = self.documents.get(self.active)
        {
            document.show(Position::new(row as u32, 0), 0, window, cx);
        }
        self.update_halted_line(cx);
        cx.notify();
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
        let Some(document) = self.documents.get(self.active) else {
            return;
        };
        let path = document.path();
        self.breakpoints.update(cx, |breakpoints, cx| {
            breakpoints.toggle(&path, row);
            cx.notify();
        });
    }

    pub fn edit_breakpoint(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.documents.get(self.active) {
            rules::edit_line(&self.breakpoints, &document.path(), row, window, cx);
        }
    }

    pub(crate) fn cursor(&self, cx: &App) -> Option<Position> {
        let document = self.documents.get(self.active)?;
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

fn explain(name: &str, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{name} already exists."),
        _ => format!("{name}: {error}"),
    }
}

#[cfg(test)]
#[path = "workbench_tests.rs"]
mod tests;
