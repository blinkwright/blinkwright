//! Connects the editor with clangd: suggestions, documentation, definitions,
//! problems and formatting.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use futures_channel::mpsc;
use gpui_kit::{
    component::{
        WindowExt as _,
        input::{
            CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, HoverProvider,
            Rope, RopeExt as _,
        },
        notification::Notification,
    },
    *,
};
use language::{
    Clangd, Client, Event, SwitchSourceHeader, compile_commands,
    lsp_types::{
        CallHierarchyIncomingCallsParams, CallHierarchyItem, CallHierarchyPrepareParams,
        CodeAction, CodeActionContext, CodeActionKind, CodeActionOrCommand, CodeActionParams,
        CompletionContext, CompletionItem, CompletionParams, CompletionResponse, Diagnostic,
        DidChangeConfigurationParams, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
        DidOpenTextDocumentParams, DidSaveTextDocumentParams, DocumentFormattingParams,
        DocumentSymbolParams, FormattingOptions, GotoDefinitionParams, GotoDefinitionResponse,
        Hover, HoverContents, HoverParams, LocationLink, MarkedString, MarkupContent, MarkupKind,
        Position, Range, ReferenceContext, ReferenceParams, RenameParams,
        TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem,
        TextDocumentPositionParams, TextEdit, VersionedTextDocumentIdentifier, WorkspaceEdit,
        WorkspaceSymbolParams,
        notification::{
            DidChangeConfiguration, DidChangeTextDocument, DidCloseTextDocument,
            DidOpenTextDocument, DidSaveTextDocument,
        },
        request::{
            CallHierarchyIncomingCalls, CallHierarchyPrepare, CodeActionRequest, Completion,
            DocumentSymbolRequest, Formatting, GotoDefinition, HoverRequest, References, Rename,
            WorkspaceSymbolRequest,
        },
    },
    path_to_uri, uri_to_path,
};

use crate::{
    calls::{self, Call, SharedCalls},
    debug::Session,
    files,
    names::{self, Kind, Symbol},
    preferences, register_hover,
    zephyr_help::{self, ZephyrHelp},
};

/// A server that keeps failing is not started again and again.
const MAX_RESTARTS: usize = 3;

/// The path of an open file. Renaming changes it for all who share it.
pub type SharedPath = Rc<RefCell<PathBuf>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No folder is open.
    Off,
    Missing,
    Running,
    Failed,
}

struct OpenFile {
    version: i32,
    text: Rope,
}

pub struct Assistant {
    state: State,
    clangd: Option<Clangd>,
    client: Option<Client>,
    /// Where the server found the build information when it started.
    build_information: Option<PathBuf>,
    restarts: usize,
    open: HashMap<PathBuf, OpenFile>,
    /// Files that only the server has open, to learn about them.
    visited: HashSet<PathBuf>,
    problems: BTreeMap<PathBuf, Vec<Diagnostic>>,
    events: Task<()>,
    /// Knows the registers of the chip.
    session: Option<WeakEntity<Session>>,
    /// Knows the options and the devicetree of Zephyr.
    zephyr: Option<Entity<ZephyrHelp>>,
    zephyr_problems: BTreeMap<PathBuf, Vec<Diagnostic>>,
}

/// A function, and where it calls another one. Some versions of clangd also
/// name who only keeps its address, such as the table of the interrupts.
#[derive(Clone, Debug, PartialEq)]
pub struct Caller {
    pub name: String,
    pub kind: Kind,
    pub path: PathBuf,
    /// Its own name.
    pub start: Position,
    pub calls: Vec<Range>,
}

/// The problems of this file changed.
pub struct ProblemsChanged(pub PathBuf);

impl EventEmitter<ProblemsChanged> for Assistant {}

impl Assistant {
    pub fn new() -> Self {
        Self {
            state: State::Off,
            clangd: None,
            client: None,
            build_information: None,
            restarts: 0,
            open: HashMap::new(),
            visited: HashSet::new(),
            problems: BTreeMap::new(),
            events: Task::ready(()),
            session: None,
            zephyr: None,
            zephyr_problems: BTreeMap::new(),
        }
    }

    /// Explains what the engine knows too: registers and the files of Zephyr.
    pub fn ask_engine(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        self.session = Some(session.downgrade());
        let zephyr = cx.new(|_| ZephyrHelp::new(session));
        cx.subscribe(&zephyr, |this, zephyr, zephyr_help::Changed(files), cx| {
            this.zephyr_problems = zephyr.read(cx).problems().clone();
            for file in files {
                cx.emit(ProblemsChanged(file.clone()));
            }
            cx.notify();
        })
        .detach();
        self.zephyr = Some(zephyr);
    }

    fn zephyr(
        &self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut ZephyrHelp, &mut Context<ZephyrHelp>),
    ) {
        if let Some(zephyr) = self.zephyr.clone() {
            zephyr.update(cx, act);
        }
    }

    /// The names of Zephyr come from the build.
    pub fn built(&self, cx: &mut Context<Self>) {
        self.zephyr(cx, |zephyr, cx| zephyr.built(cx));
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Without build information, clangd guesses the compiler options.
    pub fn knows_the_build(&self) -> bool {
        self.build_information.is_some()
    }

    pub fn problems(&self) -> impl Iterator<Item = (&Path, &Diagnostic)> {
        self.problems
            .iter()
            .chain(&self.zephyr_problems)
            .flat_map(|(path, problems)| problems.iter().map(|p| (path.as_path(), p)))
    }

    /// Another folder is open.
    pub fn open_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.zephyr(cx, |zephyr, cx| zephyr.open(folder, cx));
        self.start(folder, cx);
    }

    /// Starts clangd for a folder, if it is not already running for it.
    pub fn start(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let tools = &preferences::get(cx).tools;
        // Only Espressif's own clangd knows all ESP32 chips.
        let esp = || match project::system(folder) {
            project::System::EspIdf => tools::esp_idf()?.clangd(),
            _ => None,
        };
        let program = tools.clangd.is_none().then(esp).flatten();
        let program = program.or_else(|| tools::find(tools::Tool::Clangd, tools.clangd.as_deref()));
        let clangd = program.map(|program| Clangd {
            program,
            folder: folder.into(),
            compiler: tools.compiler.clone(),
        });
        let same = |a: &Clangd, b: &Clangd| {
            (&a.program, &a.folder, &a.compiler) == (&b.program, &b.folder, &b.compiler)
        };
        if let (Some(old), Some(new)) = (&self.clangd, &clangd)
            && same(old, new)
            && self.build_information == compile_commands(folder)
        {
            return;
        }
        self.clangd = clangd;
        self.restarts = 0;
        self.launch(cx);
    }

    /// Ends clangd with its window. On Linux it stayed after a click into the
    /// text, as if something still held that text.
    pub fn end(&mut self) {
        self.clangd = None;
        self.client = None;
        self.events = Task::ready(());
        self.state = State::Off;
    }

    fn launch(&mut self, cx: &mut Context<Self>) {
        self.client = None;
        self.open.clear();
        self.visited.clear();
        for path in std::mem::take(&mut self.problems).into_keys() {
            cx.emit(ProblemsChanged(path));
        }
        cx.notify();
        let Some(clangd) = &self.clangd else {
            self.state = State::Missing;
            return;
        };
        self.build_information = compile_commands(&clangd.folder);
        let (sender, mut receiver) = mpsc::unbounded();
        let send = move |event| drop(sender.unbounded_send(event));
        match clangd.start(send) {
            Ok(client) => {
                self.client = Some(client);
                self.state = State::Running;
            }
            Err(_) => {
                self.state = State::Failed;
                return;
            }
        }
        // Replacing this task also ends the listening to an older server.
        self.events = cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                if this.update(cx, |this, cx| this.receive(event, cx)).is_err() {
                    break;
                }
            }
        });
    }

    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Diagnostics {
                path,
                version,
                diagnostics,
            } => {
                let Some(file) = self.open.get(&path) else {
                    return;
                };
                if self.visited.contains(&path) {
                    return;
                }
                // A newer text is already on its way to the server.
                if version.is_some_and(|version| version != file.version) {
                    return;
                }
                let project = self.clangd.as_ref().map(|clangd| clangd.folder.as_path());
                let build = self.build_information.as_deref().and_then(Path::parent);
                let build = build.filter(|build| Some(*build) != project);
                if diagnostics.is_empty()
                    || is_not_own(&path, tools::tools_folder().as_deref(), build)
                    || (!self.knows_the_build() && lacks_header(&diagnostics))
                {
                    self.problems.remove(&path);
                } else {
                    self.problems.insert(path.clone(), diagnostics);
                }
                cx.emit(ProblemsChanged(path));
                cx.notify();
            }
            Event::Closed => {
                self.client = None;
                self.state = State::Failed;
                cx.notify();
                if self.restarts < MAX_RESTARTS {
                    self.restarts += 1;
                    // Files open again when their text is next sent.
                    self.launch(cx);
                }
            }
        }
    }

    /// Gives all who help the text of a file on screen.
    pub fn look_at(&mut self, path: &Path, text: &Rope, cx: &mut Context<Self>) {
        self.sync(path, text);
        self.zephyr(cx, |zephyr, cx| {
            zephyr.look_at(path, || text.to_string(), cx)
        });
    }

    /// Gives the server the current text. Does nothing if it has it already.
    pub fn sync(&mut self, path: &Path, text: &Rope) {
        self.visited.remove(path);
        let language = files::language(path);
        let (Some(client), true) = (&self.client, matches!(language, "c" | "cpp")) else {
            return;
        };
        let Some(uri) = path_to_uri(path) else {
            return;
        };
        match self.open.get_mut(path) {
            Some(file) if file.text == *text => {}
            Some(file) => {
                file.version += 1;
                file.text = text.clone();
                client.notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                    text_document: VersionedTextDocumentIdentifier::new(uri, file.version),
                    content_changes: vec![TextDocumentContentChangeEvent {
                        range: None,
                        range_length: None,
                        text: text.to_string(),
                    }],
                });
            }
            None => {
                let header = self.clangd.as_ref().and_then(|c| c.explain_header(path));
                if let Some(settings) = header {
                    client.notify::<DidChangeConfiguration>(DidChangeConfigurationParams {
                        settings,
                    });
                }
                let version = 1;
                client.notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                    text_document: TextDocumentItem::new(
                        uri,
                        language.into(),
                        version,
                        text.to_string(),
                    ),
                });
                self.open.insert(
                    path.into(),
                    OpenFile {
                        version,
                        text: text.clone(),
                    },
                );
            }
        }
    }

    pub fn saved(&self, path: &Path, cx: &mut Context<Self>) {
        self.zephyr(cx, |zephyr, cx| zephyr.saved(path, cx));
        if let (Some(client), Some(_), Some(uri)) =
            (&self.client, self.open.get(path), path_to_uri(path))
        {
            client.notify::<DidSaveTextDocument>(DidSaveTextDocumentParams {
                text_document: TextDocumentIdentifier::new(uri),
                text: None,
            });
        }
    }

    pub fn close(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.open.remove(path).is_none() {
            return;
        }
        if let (Some(client), Some(uri)) = (&self.client, path_to_uri(path)) {
            client.notify::<DidCloseTextDocument>(DidCloseTextDocumentParams {
                text_document: TextDocumentIdentifier::new(uri),
            });
        }
        self.problems.remove(path);
        cx.notify();
    }

    fn position(
        &mut self,
        path: &Path,
        text: &Rope,
        offset: usize,
    ) -> Option<(&Client, TextDocumentPositionParams)> {
        self.sync(path, text);
        self.open.get(path)?;
        let document = TextDocumentIdentifier::new(path_to_uri(path)?);
        let position = text.offset_to_position(offset);
        Some((
            self.client.as_ref()?,
            TextDocumentPositionParams::new(document, position),
        ))
    }

    /// The edits that bring a file into the project's style.
    pub fn format(
        &mut self,
        path: &Path,
        text: &Rope,
        tab_size: u32,
        insert_spaces: bool,
    ) -> Option<impl Future<Output = Result<Vec<TextEdit>>> + use<>> {
        self.sync(path, text);
        self.open.get(path)?;
        let request = self
            .client
            .as_ref()?
            .request::<Formatting>(DocumentFormattingParams {
                text_document: TextDocumentIdentifier::new(path_to_uri(path)?),
                options: FormattingOptions {
                    tab_size,
                    insert_spaces,
                    ..Default::default()
                },
                work_done_progress_params: Default::default(),
            });
        Some(async move { Ok(request.await?.unwrap_or_default()) })
    }

    /// Whether the server can say something about this file.
    pub fn knows(&self, path: &Path) -> bool {
        self.client.is_some() && self.open.contains_key(path)
    }

    /// Lets the server read files that are not open. The future ends when it
    /// knows them.
    pub fn visit(&mut self, files: Vec<(PathBuf, String)>) -> impl Future<Output = ()> + use<> {
        let mut answers = Vec::new();
        for (path, text) in files {
            if self.open.contains_key(&path) {
                continue;
            }
            // The server answers only after it has read the file.
            answers.extend(self.symbols(&path, &Rope::from(text.as_str())));
            self.visited.insert(path);
        }
        async move {
            for answer in answers {
                answer.await.ok();
            }
        }
    }

    /// Closes the files of [`Self::visit`] again.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        for path in std::mem::take(&mut self.visited) {
            self.close(&path, cx);
        }
    }

    /// What the server proposes for the problems in these lines. Each one comes
    /// with its edits, the last place first.
    fn corrections(
        &mut self,
        path: &Path,
        text: &Rope,
        lines: std::ops::RangeInclusive<u32>,
    ) -> Option<impl Future<Output = Result<Vec<CodeAction>>> + use<>> {
        self.sync(path, text);
        self.open.get(path)?;
        let uri = path_to_uri(path)?;
        let here = |problem: &&Diagnostic| {
            let Range { start, end } = problem.range;
            start.line <= *lines.end() && end.line >= *lines.start()
        };
        let problems = self.problems.get(path).into_iter().flatten();
        let diagnostics: Vec<_> = problems.filter(here).cloned().collect();
        let start = Position::new(*lines.start(), 0);
        let end = Position::new(*lines.end() + 1, 0);
        let request = self
            .client
            .as_ref()?
            .request::<CodeActionRequest>(CodeActionParams {
                text_document: TextDocumentIdentifier::new(uri),
                range: Range::new(start, end),
                context: CodeActionContext {
                    diagnostics,
                    only: Some(vec![CodeActionKind::QUICKFIX]),
                    ..Default::default()
                },
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            });
        let path = path.to_owned();
        Some(async move {
            let all = request.await?.unwrap_or_default().into_iter();
            let actions = all.filter_map(|action| match action {
                CodeActionOrCommand::CodeAction(action) => Some(action),
                CodeActionOrCommand::Command(_) => None,
            });
            // Changes of other files would happen out of sight.
            Ok(actions
                .filter(|action| edits_of(action, &path).is_some())
                .collect())
        })
    }

    /// All places that use the name at `offset`.
    pub fn references(
        &mut self,
        path: &Path,
        text: &Rope,
        offset: usize,
    ) -> Option<impl Future<Output = Result<Vec<(PathBuf, Range)>>> + use<>> {
        let (client, position) = self.position(path, text, offset)?;
        let request = client.request::<References>(ReferenceParams {
            text_document_position: position,
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: ReferenceContext {
                include_declaration: true,
            },
        });
        Some(async move {
            let places = request.await?.unwrap_or_default().into_iter();
            let places = places.filter_map(|at| Some((uri_to_path(&at.uri)?, at.range)));
            Ok(places.collect())
        })
    }

    /// The function whose name is at `offset`.
    pub fn function_at(
        &mut self,
        path: &Path,
        text: &Rope,
        offset: usize,
    ) -> Option<impl Future<Output = Result<Option<CallHierarchyItem>>> + use<>> {
        let (client, position) = self.position(path, text, offset)?;
        let request = client.request::<CallHierarchyPrepare>(CallHierarchyPrepareParams {
            text_document_position_params: position,
            work_done_progress_params: Default::default(),
        });
        Some(async move {
            // clangd also answers for variables, and names those who use them.
            let is_function = |one: &CallHierarchyItem| Kind::of(one.kind) == Kind::Function;
            let mut all = request.await?.unwrap_or_default().into_iter();
            Ok(all.find(is_function))
        })
    }

    /// Which functions call this one, from [`Self::function_at`].
    pub fn callers(
        &self,
        function: &CallHierarchyItem,
    ) -> Option<impl Future<Output = Result<Vec<Caller>>> + use<>> {
        let request = self.client.as_ref()?.request::<CallHierarchyIncomingCalls>(
            CallHierarchyIncomingCallsParams {
                item: function.clone(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            },
        );
        Some(async move {
            let calls = request.await?.unwrap_or_default().into_iter();
            let calls = calls.filter_map(|call| {
                Some(Caller {
                    name: call.from.name,
                    kind: Kind::of(call.from.kind),
                    path: uri_to_path(&call.from.uri)?,
                    start: call.from.selection_range.start,
                    calls: call.from_ranges,
                })
            });
            Ok(calls.collect())
        })
    }

    /// The edits that give the name at `offset` another one.
    pub fn rename(
        &mut self,
        path: &Path,
        text: &Rope,
        offset: usize,
        new_name: String,
    ) -> Option<impl Future<Output = Result<Option<WorkspaceEdit>>> + use<>> {
        let (client, position) = self.position(path, text, offset)?;
        let request = client.request::<Rename>(RenameParams {
            text_document_position: position,
            new_name,
            work_done_progress_params: Default::default(),
        });
        Some(async move { Ok(request.await?) })
    }

    /// Functions, types and variables of a file, in their order.
    pub fn symbols(
        &mut self,
        path: &Path,
        text: &Rope,
    ) -> Option<impl Future<Output = Result<Vec<Symbol>>> + use<>> {
        self.sync(path, text);
        self.open.get(path)?;
        let document = TextDocumentIdentifier::new(path_to_uri(path)?);
        let request =
            self.client
                .as_ref()?
                .request::<DocumentSymbolRequest>(DocumentSymbolParams {
                    text_document: document,
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                });
        let (path, text) = (path.to_owned(), text.to_string());
        Some(async move { Ok(names::of_file(&path, &text, request.await?)) })
    }

    /// Names of the whole project that are like `query`, without the SDK. Those
    /// of the open file are there before clangd has read the project.
    pub fn names(
        &mut self,
        query: &str,
        folder: &Path,
        front: Option<(PathBuf, Rope)>,
    ) -> Option<impl Future<Output = Vec<Symbol>> + use<>> {
        let own = front.and_then(|(path, text)| self.symbols(&path, &text));
        let params = WorkspaceSymbolParams {
            query: query.to_owned(),
            ..Default::default()
        };
        let request = self
            .client
            .as_ref()?
            .request::<WorkspaceSymbolRequest>(params);
        let folder = folder.to_owned();
        Some(async move {
            let own = match own {
                Some(own) => own.await.unwrap_or_default(),
                None => Vec::new(),
            };
            let found = request.await.unwrap_or_default();
            names::joined(own, names::of_project(&folder, found))
        })
    }

    /// The header of a source file, or the source file of a header.
    pub fn counterpart(
        &mut self,
        path: &Path,
        text: &Rope,
    ) -> Option<impl Future<Output = Option<PathBuf>> + use<>> {
        self.sync(path, text);
        self.open.get(path)?;
        let request = self
            .client
            .as_ref()?
            .request::<SwitchSourceHeader>(TextDocumentIdentifier::new(path_to_uri(path)?));
        Some(async move { uri_to_path(&request.await.ok()??) })
    }
}

/// The edits of a correction that changes only this file, the last place first.
fn edits_of(action: &CodeAction, path: &Path) -> Option<Vec<TextEdit>> {
    let mut files = language::edits_by_file(action.edit.clone()?)?;
    let mut edits = files.remove(path)?;
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
    files.is_empty().then_some(edits)
}

struct Provider {
    path: SharedPath,
    calls: SharedCalls,
    assistant: Entity<Assistant>,
}

impl Provider {
    /// Who helps instead of clangd.
    fn zephyr(&self, cx: &App) -> Option<Entity<ZephyrHelp>> {
        zephyr_help::kind(&self.path.borrow())?;
        self.assistant.read(cx).zephyr.clone()
    }
}

/// Adds the language functions to an editor.
pub fn install(
    editor: &mut EditorState,
    path: SharedPath,
    calls: SharedCalls,
    assistant: Entity<Assistant>,
    show_document: component::input::ShowDocumentHandler,
) {
    let provider = Rc::new(Provider {
        path,
        calls,
        assistant,
    });
    let functions = editor.lsp_mut();
    functions.completion_provider = Some(provider.clone());
    functions.hover_provider = Some(provider.clone());
    functions.definition_provider = Some(provider.clone());
    functions.code_action_providers = vec![provider];
    functions.show_document = Some(show_document);
    functions.completion_menu.max_width = px(560.);
}

impl CodeActionProvider for Provider {
    fn id(&self) -> SharedString {
        "clangd".into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let text = state.read(cx).text().clone();
        let line = |offset| text.offset_to_position(offset).line;
        let lines = line(range.start)..=line(range.end);
        let request = self.assistant.update(cx, |assistant, _| {
            assistant.corrections(&self.path.borrow(), &text, lines)
        });
        window.spawn(cx, async move |cx| {
            let actions = match request {
                Some(request) => request.await?,
                None => Vec::new(),
            };
            if actions.is_empty() {
                // Without a word, the shortcut would seem broken.
                let message = Notification::info("clangd knows no correction for this line.");
                cx.update(|window, cx| window.push_notification(message, cx))?;
            }
            Ok(actions)
        })
    }

    fn perform_code_action(
        &self,
        state: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        if let Some(edits) = edits_of(&action, &self.path.borrow()) {
            // The editor is busy with this very call.
            window.defer(cx, move |window, cx| {
                state.update(cx, |editor, cx| editor.apply_lsp_edits(&edits, window, cx));
            });
        }
        Task::ready(Ok(()))
    }
}

impl CompletionProvider for Provider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        if let Some(zephyr) = self.zephyr(cx) {
            let items = zephyr
                .read(cx)
                .suggest(&self.path.borrow(), &text.to_string(), offset);
            return Task::ready(Ok(CompletionResponse::Array(items)));
        }
        let request = self.assistant.update(cx, |assistant, _| {
            let (client, position) = assistant.position(&self.path.borrow(), text, offset)?;
            Some(client.request::<Completion>(CompletionParams {
                text_document_position: position,
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: None,
            }))
        });
        let (before, after) = around_name(text, offset);
        let work: Task<Result<_>> = cx.background_executor().spawn(async move {
            let items = match request {
                Some(request) => match request.await? {
                    Some(CompletionResponse::Array(items)) => items,
                    Some(CompletionResponse::List(list)) => list.items,
                    None => Vec::new(),
                },
                None => Vec::new(),
            };
            Ok(arrange(items, &before, &after))
        });
        let calls = self.calls.clone();
        cx.spawn(async move |_| {
            let (items, offered) = work.await?;
            calls.borrow_mut().offered = offered;
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool {
        if !preferences::get(cx).assistance.suggest_while_typing {
            return false;
        }
        if let Some(kind) = zephyr_help::kind(&self.path.borrow()) {
            return zephyr_help::starts_suggestions(kind, new_text);
        }
        let assistant = self.assistant.read(cx);
        // The text just before the new character tells "->" from "-" and a
        // name from a number.
        let before = assistant
            .open
            .get(&*self.path.borrow())
            .map(|file| {
                let end = offset.min(file.text.len());
                let start = (0..=end.saturating_sub(32))
                    .rev()
                    .find(|start| file.text.is_char_boundary(*start))
                    .unwrap_or(0);
                if file.text.is_char_boundary(end) {
                    file.text.slice(start..end).to_string()
                } else {
                    String::new()
                }
            })
            .unwrap_or_default();
        starts_suggestions(&before, new_text)
    }
}

/// Whether typing `new` after `before` should open the list of suggestions.
fn starts_suggestions(before: &str, new: &str) -> bool {
    let mut characters = new.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        return false;
    };
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    match character {
        '.' => !before.ends_with(|c: char| c.is_ascii_digit()),
        '>' => before.ends_with('-'),
        ':' => before.ends_with(':'),
        '"' | '<' | '/' => before
            .rsplit('\n')
            .next()
            .is_some_and(|line| line.trim_start().starts_with("#include")),
        c if is_name(c) => {
            let word = before.rsplit(|c| !is_name(c)).next().unwrap_or("");
            let first = word.chars().next().unwrap_or(c);
            !first.is_numeric()
        }
        _ => false,
    }
}

/// The parts of the line before and after the name at the cursor.
fn around_name(text: &Rope, offset: usize) -> (String, String) {
    let line = text.offset_to_position(offset).line;
    let start = text.position_to_offset(&Position::new(line, 0));
    let before = text.slice(start..offset).to_string();
    let name = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
    let after = text.slice(offset..text.len()).chars();
    let after = after.take_while(|c| *c != '\n').collect();
    (name.to_owned(), after)
}

/// clangd marks some names with a leading space or bullet and sorts by a key.
/// Functions get their parameters, which come back a second time.
fn arrange(
    mut items: Vec<CompletionItem>,
    before: &str,
    after: &str,
) -> (Vec<CompletionItem>, Vec<Call>) {
    let mut offered = Vec::new();
    items.sort_by(|a, b| a.sort_text.cmp(&b.sort_text));
    for item in &mut items {
        item.label = item.label.trim_start_matches([' ', '•']).to_owned();
        // The names are plain text: the kit inserts no placeholders.
        if let Some(filter) = &item.filter_text
            && !item.label.starts_with(filter.as_str())
        {
            item.filter_text = None;
        }
        offered.extend(calls::complete(item, before, after));
    }
    (items, offered)
}

impl HoverProvider for Provider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        // While something is dragged, it would lie above the area to drop it.
        if !preferences::get(cx).assistance.show_documentation || cx.has_active_drag() {
            return Task::ready(Ok(None));
        }
        if let Some(zephyr) = self.zephyr(cx) {
            let text = text.to_string();
            let about = zephyr.read(cx).explain(&self.path.borrow(), &text, offset);
            return Task::ready(Ok(about.map(|value| Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: None,
            })));
        }
        let request = self.assistant.update(cx, |assistant, _| {
            let (client, position) = assistant.position(&self.path.borrow(), text, offset)?;
            Some(client.request::<HoverRequest>(HoverParams {
                text_document_position_params: position,
                work_done_progress_params: Default::default(),
            }))
        });
        let session = self.assistant.read(cx).session.clone();
        let register =
            session.and_then(|session| register_hover::explain(&session, text, offset, cx));
        cx.background_executor().spawn(async move {
            let register = match register {
                Some(register) => register.await,
                None => None,
            };
            let known = match request {
                Some(request) => request.await.map_err(Into::into),
                None => Ok(None),
            };
            let Some(register) = register else {
                return known;
            };
            // What the register is for matters more than its declaration.
            let (range, declaration) = match known.ok().flatten() {
                Some(hover) => (hover.range, markdown(hover.contents)),
                None => (None, String::new()),
            };
            let value = match declaration.is_empty() {
                true => register,
                false => format!("{register}\n\n---\n\n{declaration}"),
            };
            let contents = HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            });
            Ok(Some(Hover { contents, range }))
        })
    }
}

fn markdown(contents: HoverContents) -> String {
    let text = |marked| match marked {
        MarkedString::String(text) => text,
        MarkedString::LanguageString(code) => {
            format!("```{}\n{}\n```", code.language, code.value)
        }
    };
    match contents {
        HoverContents::Markup(markup) => markup.value,
        HoverContents::Scalar(marked) => text(marked),
        HoverContents::Array(all) => all.into_iter().map(text).collect::<Vec<_>>().join("\n\n"),
    }
}

impl DefinitionProvider for Provider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let request = self.assistant.update(cx, |assistant, _| {
            let (client, position) = assistant.position(&self.path.borrow(), text, offset)?;
            Some(client.request::<GotoDefinition>(GotoDefinitionParams {
                text_document_position_params: position,
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
            }))
        });
        cx.background_executor().spawn(async move {
            let Some(request) = request else {
                return Ok(Vec::new());
            };
            let locations = match request.await? {
                Some(GotoDefinitionResponse::Link(links)) => return Ok(links),
                Some(GotoDefinitionResponse::Array(locations)) => locations,
                Some(GotoDefinitionResponse::Scalar(location)) => vec![location],
                None => Vec::new(),
            };
            Ok(locations
                .into_iter()
                .map(|location| LocationLink {
                    origin_selection_range: None,
                    target_uri: location.uri,
                    target_range: location.range,
                    target_selection_range: location.range,
                })
                .collect())
        })
    }
}

/// Files of an SDK and those that a build made. Alone, most of their headers do
/// not compile, so clangd finds errors that nobody can or has to correct.
fn is_not_own(path: &Path, tools: Option<&Path>, build: Option<&Path>) -> bool {
    [tools, build]
        .into_iter()
        .flatten()
        .any(|folder| path.starts_with(folder))
}

/// Each name of a header that clangd does not find is an error too. Before the
/// first build nobody can tell them from real ones.
fn lacks_header(diagnostics: &[Diagnostic]) -> bool {
    let mut messages = diagnostics.iter().map(|one| one.message.as_str());
    messages.any(|message| message.contains("' file not found"))
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, is_not_own, lacks_header, starts_suggestions};
    use std::path::Path;

    #[test]
    fn a_missing_header_makes_the_other_errors_worthless() {
        let of = |messages: &[&str]| -> Vec<_> {
            let one = |message: &&str| Diagnostic {
                message: (*message).into(),
                ..Diagnostic::default()
            };
            messages.iter().map(one).collect()
        };
        let guessed = [
            "'zephyr/kernel.h' file not found",
            "Use of undeclared identifier 'queue'",
        ];
        assert!(lacks_header(&of(&guessed)));
        assert!(!lacks_header(&of(&guessed[1..])));
        assert!(!lacks_header(&[]));
    }

    #[test]
    fn headers_of_an_sdk_have_no_problems() {
        let (tools, build) = (Path::new("/home/.tools"), Path::new("/app/build/app"));
        let is_not_own = |path: &str| is_not_own(Path::new(path), Some(tools), Some(build));
        assert!(is_not_own(
            "/home/.tools/ncs/zephyr/include/zephyr/device.h"
        ));
        assert!(is_not_own(
            "/app/build/app/zephyr/include/generated/device.h"
        ));
        assert!(!is_not_own("/app/src/main.c"));
        assert!(!is_not_own("/common/main.h"));
    }

    #[test]
    fn suggestions_start_at_names_and_members() {
        for (before, new) in [
            ("", "m"),
            ("int mo", "t"),
            ("motor", "."),
            ("motor-", ">"),
            ("std:", ":"),
            ("#include ", "<"),
            ("x;\n  #include \"drivers", "/"),
        ] {
            assert!(starts_suggestions(before, new), "{before}{new}");
        }
        for (before, new) in [
            ("0", "x"),
            ("0x4", "f"),
            ("1", "."),
            ("a ", ">"),
            ("a ", "/"),
            ("x ", "\""),
            ("a", ";"),
            ("a", "pasted text"),
            ("a", ""),
        ] {
            assert!(!starts_suggestions(before, new), "{before}{new}");
        }
    }
}
