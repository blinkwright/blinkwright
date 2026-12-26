//! One box to go to a file or to find a command by name.

use crate::names::Symbol;

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
        command::{Command, CommandItem, CommandState},
        h_flex,
        input::{Escape, Position},
        kbd::Kbd,
        v_flex,
    },
    *,
};

const MAX_RESULTS: usize = 60;

#[derive(Clone)]
pub enum Choice {
    File(PathBuf),
    Command(usize),
    Symbol(usize),
}

/// What there is to choose from.
#[derive(Default)]
pub struct Content {
    pub folder: PathBuf,
    pub files: Rc<Vec<PathBuf>>,
    pub commands: Vec<NamedAction>,
    /// Names of functions, types and variables.
    pub symbols: Vec<Symbol>,
    /// Gets other names for what the user types.
    pub find: Option<Find>,
}

pub type Find = Rc<dyn Fn(&str, &mut App) -> Option<Task<Vec<Symbol>>>>;
/// One letter is part of nearly every name.
const SHORTEST_NAME: usize = 2;

/// Where the user wants to go.
pub enum Chosen<'a> {
    File(&'a Path),
    Place(&'a Path, Position),
}

/// A name in the list and what it does.
pub type NamedAction = (&'static str, fn() -> Box<dyn Action>);

struct Palette {
    content: Content,
    results: Vec<Choice>,
    /// Another letter replaces, and so cancels, the question before.
    finding: Option<Task<()>>,
}

impl Palette {
    /// Shows the names that it has at once, and others when they arrive.
    fn typed(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search(query);
        let long_enough = query.trim().len() >= SHORTEST_NAME;
        let find = self.content.find.clone().filter(|_| long_enough);
        let request = find.and_then(|find| find(query.trim(), cx));
        let query = query.to_owned();
        self.finding = request.map(|request| {
            cx.spawn_in(window, async move |this, cx| {
                let symbols = request.await;
                this.update_in(cx, |this, window, _| {
                    this.content.symbols = symbols;
                    this.search(&query);
                    window.refresh();
                })
                .ok();
            })
        });
    }

    fn search(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        let files = self.content.files.iter().filter_map(|path| {
            let relative = path.strip_prefix(&self.content.folder).unwrap_or(path);
            let score = rank(&relative.to_string_lossy(), &query)?;
            Some((score, Choice::File(path.clone())))
        });
        let symbols = self.content.symbols.iter().enumerate();
        let symbols = symbols.filter_map(|(index, symbol)| {
            Some((rank(&symbol.name, &query)?, Choice::Symbol(index)))
        });
        let commands = self
            .content
            .commands
            .iter()
            .enumerate()
            .filter_map(|(index, (name, _))| Some((rank(name, &query)?, Choice::Command(index))));
        let mut results: Vec<_> = files.chain(commands).chain(symbols).collect();
        // Equal results keep the order of the project.
        results.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        results.truncate(MAX_RESULTS);
        self.results = results.into_iter().map(|(_, choice)| choice).collect();
    }
}

/// How well `text` matches. The letters must appear in order. Letters side by
/// side, at the start of a word or in the file name count more.
fn rank(text: &str, query: &str) -> Option<i32> {
    let text = text.to_lowercase();
    let name = text.rfind(['/', '\\']).map_or(0, |i| i + 1);
    if query.is_empty() {
        return Some(0);
    }
    if let Some(at) = text[name..].find(query) {
        let start = if at == 0 { 400 } else { 200 };
        return Some(1000 + start - (text.len() - name) as i32);
    }
    let mut score = 0;
    let mut letters = query.chars().filter(|c| !c.is_whitespace()).peekable();
    let mut previous = None;
    let mut last_match = None;
    for (i, c) in text.char_indices() {
        if letters.peek() == Some(&c) {
            letters.next();
            score += 1;
            if last_match.is_some() && last_match == previous {
                score += 5;
            }
            if previous.is_none_or(|p: (usize, char)| !p.1.is_alphanumeric()) {
                score += 8;
            }
            if i >= name {
                score += 3;
            }
            last_match = Some((i, c));
        }
        previous = Some((i, c));
    }
    letters.peek().is_none().then_some(score)
}

pub fn open(
    placeholder: &'static str,
    content: Content,
    on_open: impl Fn(Chosen, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let mut palette = Palette {
        content,
        results: Vec::new(),
        finding: None,
    };
    palette.search("");
    let palette = cx.new(|_| palette);
    let state = cx.new(|cx| CommandState::new(window, cx));
    let needs_focus = Rc::new(Cell::new(true));
    let on_open = Rc::new(on_open);
    // Commands act on what had the focus before the dialog.
    let focus = window.focused(cx);

    crate::pages::open(window, cx, move |dialog, _, _| {
        let (palette, state) = (palette.clone(), state.clone());
        let (on_open, focus) = (on_open.clone(), focus.clone());
        let needs_focus = needs_focus.clone();
        dialog
            .close_button(false)
            .p_0()
            .w(px(620.))
            .content(move |content, window, cx| {
                if needs_focus.replace(false) {
                    let state = state.clone();
                    window.defer(cx, move |window, cx| {
                        state.read(cx).focus_handle(cx).focus(window, cx);
                    });
                }
                let (query, confirm) = (palette.clone(), palette.clone());
                let (on_open, focus) = (on_open.clone(), focus.clone());
                // One press closes the box. By default the first only clears it.
                let close = |_: &Escape, window: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    window.close_dialog(cx);
                };
                content.child(
                    div().capture_action(close).child(
                        Command::new(&state)
                            .large()
                            .bordered(false)
                            .rounded(cx.theme().radius_lg)
                            .max_h(px(420.))
                            .placeholder(placeholder)
                            .filterable(false)
                            .on_query(move |text, window, cx| {
                                query.update(cx, |palette, cx| palette.typed(text, window, cx));
                                window.refresh();
                            })
                            .on_confirm(move |index, window, cx| {
                                let Some(choice) = confirm.read(cx).results.get(index.row).cloned()
                                else {
                                    return;
                                };
                                window.close_dialog(cx);
                                let content = &confirm.read(cx).content;
                                match choice {
                                    Choice::File(path) => {
                                        on_open(Chosen::File(&path), window, cx);
                                    }
                                    Choice::Symbol(index) => {
                                        let Symbol { path, start, .. } =
                                            content.symbols[index].clone();
                                        on_open(Chosen::Place(&path, start), window, cx);
                                    }
                                    Choice::Command(index) => {
                                        let action = content.commands[index].1();
                                        if let Some(focus) = &focus {
                                            focus.focus(window, cx);
                                        }
                                        window.dispatch_action(action, cx);
                                    }
                                }
                            })
                            .items(items(palette.read(cx))),
                    ),
                )
            })
    });
}

fn items(palette: &Palette) -> Vec<CommandItem> {
    palette
        .results
        .iter()
        .map(|choice| match choice {
            Choice::File(path) => {
                let relative = path.strip_prefix(&palette.content.folder).unwrap_or(path);
                let name: SharedString = file_name(path);
                let icon = crate::files::icon(path);
                let folder: SharedString = relative
                    .parent()
                    .map(|parent| parent.display().to_string())
                    .unwrap_or_default()
                    .into();
                CommandItem::new().label(name.clone()).child(move |_, cx| {
                    row(icon, name.clone(), cx).child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(folder.clone()),
                    )
                })
            }
            Choice::Symbol(index) => {
                let Symbol {
                    name,
                    detail,
                    kind,
                    path,
                    start,
                    ..
                } = palette.content.symbols[*index].clone();
                let name = SharedString::from(name);
                let line = start.line + 1;
                // One file needs no name.
                let place = SharedString::from(match palette.content.find {
                    Some(_) => format!("{}:{line}", file_name(&path)),
                    None => line.to_string(),
                });
                let detail = SharedString::from(detail);
                CommandItem::new().label(name.clone()).child(move |_, cx| {
                    let muted = || div().text_xs().text_color(cx.theme().muted_foreground);
                    row(kind.icon(), name.clone(), cx)
                        .child(muted().flex_1().truncate().child(detail.clone()))
                        .child(muted().child(place.clone()))
                })
            }
            Choice::Command(index) => {
                let (name, action) = palette.content.commands[*index];
                CommandItem::new().label(name).child(move |window, cx| {
                    row(IconName::ChevronRight, name.into(), cx)
                        .child(div().flex_1())
                        .children(Kbd::binding_for_action(action().as_ref(), None, window))
                })
            }
        })
        .collect()
}

fn row(icon: impl Into<Icon>, name: SharedString, cx: &App) -> Div {
    h_flex()
        .w_full()
        .gap_3()
        .child(
            Into::<Icon>::into(icon)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(v_flex().flex_none().text_sm().child(name))
}

pub fn file_name(path: &Path) -> SharedString {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
        .into()
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn the_file_name_matters_most() {
        let better = |query, a, b| assert!(rank(a, query) > rank(b, query), "{query}: {a} {b}");
        better("main", "src/main.c", "main/other.c");
        better("main", "src/main.c", "src/domain.c");
        better("main", "src/main.c", "src/main_window_helpers.c");
        better("hg", "Drivers/hal_gpio.c", "Drivers/highlight.c");
        assert!(rank("src/motor.c", "sm").is_some());
        assert_eq!(rank("src/motor.c", "xyz"), None);
    }
}
