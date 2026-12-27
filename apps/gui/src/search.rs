//! Search in all files of the project.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, Position, Rope},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use language::lsp_types::{Range, TextEdit};

use crate::{
    ReplaceProject,
    assistant::{Assistant, Caller},
    files,
    git::count,
    names::{Kind, Symbol},
    palette::file_name,
    question::{Tone, note},
};

const MAX_HITS: usize = 2000;
/// More would hide the results below them.
const MOST_NAMES: usize = 5;
/// Longer lines are machine-made and would only slow the list down.
const MAX_LINE: usize = 400;
const MAX_FILE: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
struct Hit {
    row: u32,
    /// First column and length, in characters.
    column: u32,
    length: u32,
    before: SharedString,
    found: SharedString,
    after: SharedString,
}

#[derive(Clone)]
enum Row {
    File(PathBuf, usize),
    /// A function that calls the one asked for.
    Caller(Caller),
    Hit(PathBuf, Hit),
}

/// What clangd found, shown in place of a search.
enum Listed {
    Uses(SharedString),
    /// The function, and how many functions call it.
    Callers(SharedString, usize),
}

pub struct SearchPanel {
    pub(crate) input: Entity<InputState>,
    folder: PathBuf,
    files: Arc<Vec<PathBuf>>,
    rows: Arc<Vec<Row>>,
    hits: usize,
    listed: Option<Listed>,
    search: Task<()>,
    /// Functions, types and variables with such a name, above the results.
    names: Vec<Symbol>,
    naming: Option<Task<()>>,
    assistant: Entity<Assistant>,
    /// What to put in place of each result, while this is shown.
    replacing: bool,
    replacement: Entity<InputState>,
    /// The text of open files that differ from the disk.
    unsaved: HashMap<PathBuf, Rope>,
}

pub struct OpenHit {
    pub path: PathBuf,
    pub start: Position,
    pub length: u32,
}

impl EventEmitter<OpenHit> for SearchPanel {}

/// Replace the listed results. Each place comes with the text it should have.
pub struct ReplaceHits(pub Vec<(PathBuf, Vec<(String, TextEdit)>)>);

impl EventEmitter<ReplaceHits> for SearchPanel {}

impl SearchPanel {
    pub fn new(assistant: Entity<Assistant>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search in the project"));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.start(cx);
            }
        })
        .detach();
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace with"));
        cx.subscribe(&replacement, |this, _, event, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.replace_all(cx),
            _ => {}
        })
        .detach();
        Self {
            replacing: false,
            replacement,
            unsaved: HashMap::new(),
            input,
            folder: PathBuf::new(),
            files: Arc::default(),
            rows: Arc::default(),
            hits: 0,
            listed: None,
            search: Task::ready(()),
            names: Vec::new(),
            naming: None,
            assistant,
        }
    }

    pub fn set_files(&mut self, folder: PathBuf, files: Vec<PathBuf>) {
        if self.folder != folder {
            self.rows = Arc::default();
            self.hits = 0;
            self.listed = None;
            self.names.clear();
        }
        self.folder = folder;
        self.files = Arc::new(files);
    }

    /// Puts the cursor in the field, with the selected text of the editor. What
    /// the user types takes its place.
    pub fn focus(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            if !text.is_empty() && !text.contains('\n') {
                input.set_value(text, window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        // Setting the text does not count as a change by the user.
        self.start(cx);
    }

    /// Lists places that the assistant has found. `open` has the text of files
    /// that can differ from the disk.
    pub fn show_uses(
        &mut self,
        name: String,
        places: Vec<(PathBuf, Range)>,
        open: HashMap<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let listed = Listed::Uses(name.into());
        self.list(move || (listed, uses(places, &open)), cx);
    }

    /// Lists the functions that call this one, with the lines of the calls.
    pub fn show_callers(
        &mut self,
        name: String,
        callers: Vec<Caller>,
        open: HashMap<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let rows = move || {
            let rows = calls(callers, &open);
            (Listed::Callers(name.into(), calling(&rows)), rows)
        };
        self.list(rows, cx);
    }

    fn list(
        &mut self,
        rows: impl FnOnce() -> (Listed, Vec<Row>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.names.clear();
        self.naming = None;
        self.search = cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { rows() });
            let (listed, rows) = found.await;
            this.update(cx, |this, cx| {
                this.listed = Some(listed);
                this.hits = rows
                    .iter()
                    .filter(|row| matches!(row, Row::Hit(..)))
                    .count();
                this.rows = Arc::new(rows);
                cx.notify();
            })
            .ok();
        });
    }

    pub fn set_unsaved(&mut self, texts: HashMap<PathBuf, Rope>) {
        self.unsaved = texts;
    }

    /// Shows or hides the second field.
    pub fn set_replacing(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing = replacing;
        let has_query = !self.input.read(cx).value().is_empty();
        let field = if replacing && has_query {
            &self.replacement
        } else {
            &self.input
        };
        field.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Searches again, such as after replacing.
    pub fn again(&mut self, cx: &mut Context<Self>) {
        if self.listed.is_none() {
            self.start(cx);
        }
    }

    fn can_replace(&self) -> bool {
        self.replacing && self.listed.is_none() && self.hits > 0
    }

    fn replace_all(&mut self, cx: &mut Context<Self>) {
        if !self.can_replace() {
            return;
        }
        let new = self.replacement.read(cx).value();
        let mut places: Vec<(PathBuf, Vec<(String, TextEdit)>)> = Vec::new();
        for row in self.rows.iter() {
            match row {
                Row::File(path, _) => places.push((path.clone(), Vec::new())),
                Row::Hit(_, hit) => {
                    let Some((_, edits)) = places.last_mut() else {
                        continue;
                    };
                    let at = |column| Position::new(hit.row, column);
                    let range = Range::new(at(hit.column), at(hit.column + hit.length));
                    let edit = TextEdit::new(range, new.to_string());
                    edits.push((hit.found.to_string(), edit));
                }
                Row::Caller(_) => {}
            }
        }
        cx.emit(ReplaceHits(places));
    }

    /// Takes a result, or all of a file, from the list, so that it stays as it
    /// is.
    fn leave_out(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut rows = (*self.rows).clone();
        let header = rows[..=index]
            .iter()
            .rposition(|row| matches!(row, Row::File(..)));
        let Some(header) = header else { return };
        let Row::File(_, count) = &mut rows[header] else {
            return;
        };
        if index == header || *count == 1 {
            let count = *count;
            rows.drain(header..=header + count);
            self.hits -= count;
        } else {
            *count -= 1;
            rows.remove(index);
            self.hits -= 1;
        }
        self.rows = Arc::new(rows);
        cx.notify();
    }

    #[cfg(test)]
    pub fn leave_out_file(&mut self, name: &str, cx: &mut Context<Self>) {
        let is_file = |row: &Row| matches!(row, Row::File(path, _) if path.ends_with(name));
        let index = self.rows.iter().position(is_file).unwrap();
        self.leave_out(index, cx);
    }

    #[cfg(test)]
    pub fn names(&self) -> &[Symbol] {
        &self.names
    }

    /// The function that has no callers.
    #[cfg(test)]
    pub fn nobody_calls(&self) -> Option<String> {
        match &self.listed {
            Some(Listed::Callers(name, 0)) => Some(name.to_string()),
            _ => None,
        }
    }

    /// Who calls the function, with the rows of the calls.
    #[cfg(test)]
    pub fn callers(&self) -> Vec<(String, Vec<u32>)> {
        let mut all: Vec<(String, Vec<u32>)> = Vec::new();
        for row in self.rows.iter() {
            match row {
                Row::Caller(caller) => all.push((caller.name.clone(), Vec::new())),
                Row::Hit(_, hit) => all.last_mut().unwrap().1.push(hit.row),
                Row::File(..) => {}
            }
        }
        all
    }

    #[cfg(test)]
    pub fn hits(&self) -> usize {
        self.hits
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.listed = None;
        let query = self.input.read(cx).value().to_string();
        let files = self.files.clone();
        let unsaved = self.unsaved.clone();
        self.look_for_names(&query, cx);
        if query.is_empty() {
            self.search = Task::ready(());
            self.rows = Arc::default();
            self.hits = 0;
            cx.notify();
            return;
        }
        // A new search replaces, and so cancels, the one before.
        self.search = cx.spawn(async move |this, cx| {
            let (rows, hits) = cx
                .background_executor()
                .spawn(async move { search(&files, &unsaved, &query) })
                .await;
            this.update(cx, |this, cx| {
                this.rows = Arc::new(rows);
                this.hits = hits;
                cx.notify();
            })
            .ok();
        });
    }
}

impl Listed {
    fn summary(&self, hits: usize) -> String {
        match (self, hits) {
            (Self::Uses(name), 0) => format!("{name} is not used anywhere."),
            (Self::Uses(name), 1) => format!("{name} is used once"),
            (Self::Uses(name), hits) => format!("{name} is used {hits} times"),
            (Self::Callers(name, 0), _) => format!("No function calls {name} by its name."),
            (Self::Callers(name, 1), _) => format!("1 function calls {name}"),
            (Self::Callers(name, all), _) => format!("{all} functions call {name}"),
        }
    }
}

impl SearchPanel {
    /// Asks clangd, which knows where a name is made and not only where it stands.
    fn look_for_names(&mut self, query: &str, cx: &mut Context<Self>) {
        let is_name = |c: char| c.is_alphanumeric() || c == '_';
        let wanted = query.len() > 1 && query.chars().all(is_name);
        let folder = self.folder.clone();
        let request = wanted.then(|| {
            let assistant = self.assistant.clone();
            assistant.update(cx, |assistant, _| assistant.names(query, &folder, None))
        });
        let Some(request) = request.flatten() else {
            self.names.clear();
            self.naming = None;
            return;
        };
        let query = query.to_lowercase();
        self.naming = Some(cx.spawn(async move |this, cx| {
            let mut names = request.await;
            // clangd also offers names that only have the same letters.
            names.retain(|one| one.name.to_lowercase().contains(&query));
            names.truncate(MOST_NAMES);
            this.update(cx, |this, cx| {
                this.names = names;
                cx.notify();
            })
            .ok();
        }));
    }

    fn name_row(&self, index: usize, symbol: &Symbol, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (path, start) = (symbol.path.clone(), symbol.start);
        let place = format!("{}:{}", file_name(&path), start.line + 1);
        h_flex()
            .id(("name", index))
            .h(px(24.))
            .px_4()
            .gap_2()
            .text_size(px(12.5))
            .cursor_pointer()
            .hover(|row| row.bg(cx.theme().sidebar_accent))
            .child(symbol.kind.icon().xsmall().text_color(muted))
            .child(div().truncate().child(symbol.name.clone()))
            .child(div().flex_1())
            .child(div().flex_none().text_xs().text_color(muted).child(place))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(OpenHit {
                    path: path.clone(),
                    start,
                    length: 0,
                });
            }))
    }
}

fn uses(mut places: Vec<(PathBuf, Range)>, open: &HashMap<PathBuf, String>) -> Vec<Row> {
    places.sort_by(|a, b| (&a.0, a.1.start).cmp(&(&b.0, b.1.start)));
    places.dedup();
    let mut rows = Vec::new();
    for group in places.chunk_by(|a, b| a.0 == b.0) {
        let path = &group[0].0;
        let text = text_of(path, open);
        let lines: Vec<&str> = text.lines().collect();
        rows.push(Row::File(path.clone(), group.len()));
        rows.extend(group.iter().map(|(_, range)| found(path, &lines, range)));
    }
    rows
}

fn calls(mut callers: Vec<Caller>, open: &HashMap<PathBuf, String>) -> Vec<Row> {
    callers.sort_by(|a, b| (&a.path, a.start).cmp(&(&b.path, b.start)));
    let mut rows = Vec::new();
    for file in callers.chunk_by_mut(|a, b| a.path == b.path) {
        let text = text_of(&file[0].path, open);
        let lines: Vec<&str> = text.lines().collect();
        for caller in file {
            caller.calls.sort_by_key(|range| range.start);
            rows.push(Row::Caller(caller.clone()));
            let calls = caller.calls.iter();
            rows.extend(calls.map(|range| found(&caller.path, &lines, range)));
        }
    }
    rows
}

/// How many functions really call it. Others only pass its address on.
fn calling(rows: &[Row]) -> usize {
    let mut count = 0;
    let mut is_new = false;
    for row in rows {
        match row {
            Row::Caller(caller) => is_new = caller.kind == Kind::Function,
            Row::Hit(_, hit) if is_new && hit.after.trim_start().starts_with('(') => {
                count += 1;
                is_new = false;
            }
            _ => {}
        }
    }
    count
}

fn text_of(path: &Path, open: &HashMap<PathBuf, String>) -> String {
    match open.get(path) {
        Some(text) => text.clone(),
        None => fs::read_to_string(path).unwrap_or_default(),
    }
}

/// The line of a place that clangd names.
fn found(path: &Path, lines: &[&str], range: &Range) -> Row {
    let line = lines.get(range.start.line as usize).unwrap_or(&"");
    let characters: Vec<char> = line.chars().take(MAX_LINE).collect();
    let start = range.start.character;
    let end = if range.end.line == range.start.line {
        range.end.character.max(start)
    } else {
        start
    };
    let hit = hit(range.start.line, &characters, start, end);
    Row::Hit(path.to_owned(), hit)
}

/// Columns outside the line give a hit without text.
fn hit(row: u32, line: &[char], start: u32, end: u32) -> Hit {
    let at = |column: u32| (column as usize).min(line.len());
    let part = |range: &[char]| -> String { range.iter().collect() };
    Hit {
        row,
        column: start,
        length: end - start,
        before: part(&line[..at(start)]).trim_start().to_owned().into(),
        found: part(&line[at(start)..at(end)]).into(),
        after: part(&line[at(end)..]).into(),
    }
}

/// The C and C++ files that contain a name, with their text.
pub fn files_with_name(files: &[PathBuf], name: &str) -> Vec<(PathBuf, String)> {
    let is_letter = |c: char| c.is_alphanumeric() || c == '_';
    let contains = |text: &str| {
        text.match_indices(name).any(|(at, _)| {
            !text[..at].ends_with(is_letter) && !text[at + name.len()..].starts_with(is_letter)
        })
    };
    let small = |path: &&PathBuf| fs::metadata(path).is_ok_and(|m| m.len() <= MAX_FILE);
    let code = files.iter().filter(|path| is_code(path)).filter(small);
    let texts = code.filter_map(|path| Some((path.clone(), fs::read_to_string(path).ok()?)));
    texts.filter(|(_, text)| contains(text)).collect()
}

fn is_code(path: &Path) -> bool {
    matches!(files::language(path), "c" | "cpp")
}

fn search(files: &[PathBuf], unsaved: &HashMap<PathBuf, Rope>, query: &str) -> (Vec<Row>, usize) {
    let (mut rows, mut count) = (Vec::new(), 0);
    for path in files {
        let text = match unsaved.get(path) {
            Some(text) => text.to_string(),
            None if fs::metadata(path).map_or(0, |m| m.len()) > MAX_FILE => continue,
            None => match fs::read_to_string(path) {
                Ok(text) => text,
                Err(_) => continue,
            },
        };
        let mut hits = find(&text, query);
        hits.truncate(MAX_HITS - count);
        if !hits.is_empty() {
            count += hits.len();
            rows.push(Row::File(path.clone(), hits.len()));
            rows.extend(hits.into_iter().map(|hit| Row::Hit(path.clone(), hit)));
        }
        if count == MAX_HITS {
            break;
        }
    }
    (rows, count)
}

/// Ignores case, unless the query contains a capital letter.
fn find(text: &str, query: &str) -> Vec<Hit> {
    let exact = query.chars().any(char::is_uppercase);
    let fold = |c: char| {
        if exact {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let query: Vec<char> = query.chars().map(fold).collect();
    let mut hits = Vec::new();
    for (row, line) in text.lines().enumerate() {
        if line.len() > MAX_LINE {
            continue;
        }
        let characters: Vec<char> = line.chars().collect();
        let mut column = 0;
        while column + query.len() <= characters.len() {
            let end = column + query.len();
            if !characters[column..end]
                .iter()
                .zip(&query)
                .all(|(a, b)| fold(*a) == *b)
            {
                column += 1;
                continue;
            }
            hits.push(hit(row as u32, &characters, column as u32, end as u32));
            column = end;
        }
    }
    hits
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.clone();
        let folder = self.folder.clone();
        let view = cx.entity();
        let empty = self.input.read(cx).value().is_empty();
        let summary = match self.hits {
            hits if let Some(listed) = &self.listed => listed.summary(hits),
            _ if empty => "A capital letter makes the search exact.".to_owned(),
            0 => "Nothing found.".to_owned(),
            1 => "1 result".to_owned(),
            MAX_HITS => format!("First {MAX_HITS} results"),
            hits => format!("{hits} results"),
        };
        // An interrupt or a task has no caller in the code.
        let is_called = !matches!(self.listed, Some(Listed::Callers(_, 0)));
        let nobody = (!is_called).then(|| {
            div().px_3().child(
                note(
                    Tone::Info,
                    "Something else may start it",
                    "The chip calls the handler of an interrupt. Tasks and callbacks are called through a pointer.",
                    cx,
                ),
            )
        });
        let can_replace = self.can_replace();
        let new = can_replace.then(|| self.replacement.read(cx).value());
        let files = rows.iter().filter(|row| matches!(row, Row::File(..)));
        let files = count(files.count(), "file");
        let toggle = Button::new("replace-mode")
            .ghost()
            .small()
            .icon(IconName::Replace)
            // Tab goes on to the new text.
            .tab_stop(false)
            .selected(self.replacing)
            .tooltip_with_action("Replace in the project", &ReplaceProject, None)
            .on_click(cx.listener(|this, _, window, cx| {
                this.set_replacing(!this.replacing, window, cx);
            }));
        let removes = self.replacement.read(cx).value().is_empty();
        let replace = self.replacing.then(|| {
            v_flex()
                .px_3()
                .gap_2()
                .child(Input::new(&self.replacement).small().cleanable(true))
                .child(
                    Button::new("replace-all")
                        .primary()
                        .small()
                        .w_full()
                        .label(if can_replace {
                            let verb = if removes { "Remove" } else { "Replace" };
                            format!("{verb} {} in {files}", count(self.hits, "result"))
                        } else {
                            "Replace".to_owned()
                        })
                        .disabled(!can_replace)
                        .on_click(cx.listener(|this, _, _, cx| this.replace_all(cx))),
                )
        });
        let shown = self.names.iter().filter(|_| !self.replacing).enumerate();
        let names: Vec<_> = shown
            .map(|(index, symbol)| self.name_row(index, symbol, cx).into_any_element())
            .collect();
        let heading = |text: &'static str| {
            div()
                .px_4()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let names = (!names.is_empty()).then(|| {
            v_flex()
                .flex_none()
                .pb_1()
                .child(heading("Functions, variables and types"))
                .children(names)
        });
        v_flex()
            .size_full()
            // Room for the ring around the focused field.
            .pt_1()
            .gap_2()
            .child(
                h_flex()
                    .px_3()
                    .gap_1()
                    .child(
                        Input::new(&self.input).small().cleanable(true).prefix(
                            component::Icon::new(IconName::Search)
                                .xsmall()
                                .text_color(cx.theme().muted_foreground),
                        ),
                    )
                    .child(toggle),
            )
            .children(replace)
            .children(names)
            .child(
                div()
                    .px_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .children(nobody)
            .child(
                uniform_list("search-results", rows.len(), move |range, _, cx| {
                    range
                        .map(|index| {
                            result_row(index, &rows[index], new.as_ref(), &folder, &view, cx)
                        })
                        .collect()
                })
                .flex_1(),
            )
    }
}

fn result_row(
    index: usize,
    row: &Row,
    new: Option<&SharedString>,
    folder: &Path,
    view: &Entity<SearchPanel>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let base = h_flex()
        .id(index)
        .group("result")
        .w_full()
        .h(px(24.))
        .px_4()
        .text_size(px(12.5))
        .whitespace_nowrap()
        .overflow_hidden();
    // Before the results are replaced, some can be left out.
    let leave_out = new.map(|_| {
        let view = view.clone();
        div()
            .absolute()
            .right_1()
            .invisible()
            .group_hover("result", |button| button.visible())
            .child(
                Button::new(("leave-out", index))
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Leave out")
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        view.update(cx, |this, cx| this.leave_out(index, cx));
                    }),
            )
    });
    let base = base.relative().children(leave_out);
    match row {
        Row::File(path, count) => {
            let parent = path.parent().and_then(|p| p.strip_prefix(folder).ok());
            base.gap_2()
                .child(div().font_weight(FontWeight::MEDIUM).child(file_name(path)))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .children(parent.map(|p| p.display().to_string())),
                )
                .child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(count.to_string()),
                )
        }
        Row::Caller(caller) => {
            let (view, path, start) = (view.clone(), caller.path.clone(), caller.start);
            let place = format!("{}:{}", file_name(&path), start.line + 1);
            base.gap_2()
                .cursor_pointer()
                .hover(|row| row.bg(theme.sidebar_accent))
                .child(
                    caller
                        .kind
                        .icon()
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(caller.name.clone()),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(place),
                )
                .on_click(move |_, _, cx| {
                    let path = path.clone();
                    view.update(cx, |_, cx| {
                        cx.emit(OpenHit {
                            path,
                            start,
                            length: 0,
                        });
                    });
                })
        }
        Row::Hit(path, hit) => {
            let (view, path, hit_to_open) = (view.clone(), path.clone(), hit.clone());
            // Long text before the match would push it out of sight.
            let skip = hit.before.chars().count().saturating_sub(18);
            let before: String = hit.before.chars().skip(skip).collect();
            base.cursor_pointer()
                .font_family(theme.mono_font_family.clone())
                .hover(|row| row.bg(theme.sidebar_accent))
                .child(
                    div()
                        .w(px(40.))
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child((hit.row + 1).to_string()),
                )
                .when(skip > 0, |row| row.child("…"))
                .child(before)
                .child(match new {
                    None => div()
                        .bg(theme.warning.opacity(0.25))
                        .child(hit.found.clone()),
                    Some(new) => h_flex()
                        .child(
                            div()
                                .line_through()
                                .bg(theme.danger.opacity(0.25))
                                .child(hit.found.clone()),
                        )
                        .child(div().bg(theme.success.opacity(0.25)).child(new.clone())),
                })
                .child(hit.after.clone())
                .on_click(move |_, _, cx| {
                    view.update(cx, |_, cx| {
                        cx.emit(OpenHit {
                            path: path.clone(),
                            start: Position::new(hit_to_open.row, hit_to_open.column),
                            length: hit_to_open.length,
                        });
                    });
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{Caller, Kind, Position, Range, Row, calling, calls, find};

    #[test]
    fn passing_a_function_on_is_no_call() {
        let text = "[15] = tick,\n  tick();\n  tick ();\n  start(tick, 5);\n";
        let open = HashMap::from([("a.c".into(), text.to_owned())]);
        let caller = |name: &str, kind, places: &[(u32, u32)]| Caller {
            name: name.into(),
            kind,
            path: "a.c".into(),
            start: Position::new(places[0].0, 0),
            calls: places
                .iter()
                .map(|(row, at)| Range::new(Position::new(*row, *at), Position::new(*row, at + 4)))
                .collect(),
        };
        let table = caller("vectors", Kind::Variable, &[(0, 7)]);
        let twice = caller("twice", Kind::Function, &[(1, 2), (2, 2)]);
        let task = caller("task", Kind::Function, &[(3, 8)]);
        let rows = calls(vec![task.clone(), twice, table.clone()], &open);
        assert_eq!(calling(&rows), 1);
        assert_eq!(calling(&calls(vec![table, task], &open)), 0);
        let names = rows.iter().filter_map(|row| match row {
            Row::Caller(caller) => Some(caller.name.as_str()),
            _ => None,
        });
        assert_eq!(names.collect::<Vec<_>>(), ["vectors", "twice", "task"]);
    }

    #[test]
    fn capital_letters_make_the_search_exact() {
        let text = "int Motor;\n  motor_t motor; // più motor\n";
        let places = |query| -> Vec<_> {
            find(text, query)
                .iter()
                .map(|hit| (hit.row, hit.column))
                .collect()
        };
        assert_eq!(places("motor"), [(0, 4), (1, 2), (1, 10), (1, 24)]);
        assert_eq!(places("Motor"), [(0, 4)]);
        assert_eq!(find(text, "motor")[1].after, "_t motor; // più motor");
    }
}
