//! Search in all files of the project.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState, Position},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::palette::file_name;

const MAX_HITS: usize = 2000;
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
    Hit(PathBuf, Hit),
}

pub struct SearchPanel {
    input: Entity<InputState>,
    folder: PathBuf,
    files: Arc<Vec<PathBuf>>,
    rows: Arc<Vec<Row>>,
    hits: usize,
    search: Task<()>,
}

pub struct OpenHit {
    pub path: PathBuf,
    pub start: Position,
    pub length: u32,
}

impl EventEmitter<OpenHit> for SearchPanel {}

impl SearchPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search in the project"));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.start(cx);
            }
        })
        .detach();
        Self {
            input,
            folder: PathBuf::new(),
            files: Arc::default(),
            rows: Arc::default(),
            hits: 0,
            search: Task::ready(()),
        }
    }

    pub fn set_files(&mut self, folder: PathBuf, files: Vec<PathBuf>) {
        if self.folder != folder {
            self.rows = Arc::default();
            self.hits = 0;
        }
        self.folder = folder;
        self.files = Arc::new(files);
    }

    /// Puts the cursor in the field, with the selected text of the editor.
    pub fn focus(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            if !text.is_empty() && !text.contains('\n') {
                input.set_value(text, window, cx);
            }
            input.focus(window, cx);
        });
        // Setting the text does not count as a change by the user.
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        let files = self.files.clone();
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
                .spawn(async move { search(&files, &query) })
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

fn search(files: &[PathBuf], query: &str) -> (Vec<Row>, usize) {
    let (mut rows, mut count) = (Vec::new(), 0);
    for path in files {
        if fs::metadata(path).map_or(0, |m| m.len()) > MAX_FILE {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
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
            let part = |range: &[char]| -> String { range.iter().collect() };
            hits.push(Hit {
                row: row as u32,
                column: column as u32,
                length: query.len() as u32,
                before: part(&characters[..column]).trim_start().to_owned().into(),
                found: part(&characters[column..end]).into(),
                after: part(&characters[end..]).into(),
            });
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
            _ if empty => "A capital letter makes the search exact.".to_owned(),
            0 => "Nothing found.".to_owned(),
            1 => "1 result".to_owned(),
            MAX_HITS => format!("First {MAX_HITS} results"),
            hits => format!("{hits} results"),
        };
        v_flex()
            .size_full()
            // Room for the ring around the focused field.
            .pt_1()
            .gap_2()
            .child(
                div().px_3().child(
                    Input::new(&self.input).small().cleanable(true).prefix(
                        component::Icon::new(IconName::Search)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    ),
                ),
            )
            .child(
                div()
                    .px_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .child(
                uniform_list("search-results", rows.len(), move |range, _, cx| {
                    range
                        .map(|index| result_row(index, &rows[index], &folder, &view, cx))
                        .collect()
                })
                .flex_1(),
            )
    }
}

fn result_row(
    index: usize,
    row: &Row,
    folder: &Path,
    view: &Entity<SearchPanel>,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let base = h_flex()
        .id(index)
        .w_full()
        .h(px(24.))
        .px_4()
        .text_size(px(12.5))
        .whitespace_nowrap()
        .overflow_hidden();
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
                .child(
                    div()
                        .bg(theme.warning.opacity(0.25))
                        .child(hit.found.clone()),
                )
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
    use super::find;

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
