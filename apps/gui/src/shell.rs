//! The terminal below the editor: draws what the shell shows and sends it keys.

use std::{cell::Cell, ops::Range, path::PathBuf};

use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::Button,
        h_flex,
        input::{Copy, Paste},
        menu::{ContextMenuExt as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use terminal::{Color, Event, Modifiers, Place, Run, Screen, Select, Shape, Size, Terminal};

use crate::debug::mono;

/// Where shortcuts mean the shell and not the window.
pub const CONTEXT: &str = "Terminal";

const FONT_SIZE: Pixels = px(12.5);
const LINE_HEIGHT: Pixels = px(18.);

enum State {
    /// Nobody has opened the panel yet.
    Waiting,
    Running(Terminal),
    /// What it showed last can still be read.
    Ended(Terminal),
    Failed(String),
}

/// Where the characters are in the window.
#[derive(Clone, Copy)]
struct Grid {
    bounds: Bounds<Pixels>,
    cell: Pixels,
}

pub struct ShellView {
    folder: Option<PathBuf>,
    state: State,
    focus: FocusHandle,
    grid: Cell<Option<Grid>>,
    /// Letters that wait for the next key, for example an accent.
    marked: String,
    selecting: bool,
    /// Parts of a line that a trackpad has moved so far.
    scrolled: Pixels,
    /// Follows the shell. A new one replaces it.
    events: Task<()>,
}

impl ShellView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            folder: None,
            state: State::Waiting,
            focus: cx.focus_handle(),
            grid: Cell::new(None),
            marked: String::new(),
            selecting: false,
            scrolled: px(0.),
            events: Task::ready(()),
        }
    }

    /// Another project. Its shell starts when it is shown.
    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.folder.as_ref() != Some(&folder) {
            self.folder = Some(folder);
            self.state = State::Waiting;
            self.events = Task::ready(());
            cx.notify();
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(cx);
        self.focus.focus(window, cx);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Starts the shell, if there is none.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Waiting) {
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        let (sender, events) = unbounded();
        let terminal = Terminal::start(folder, move |event| {
            sender.unbounded_send(event).ok();
        });
        self.state = match terminal {
            Ok(terminal) => {
                self.follow(events, cx);
                State::Running(terminal)
            }
            Err(error) => State::Failed(format!(
                "The shell does not start. {} Check the default shell of your user.",
                storage::explain(&error)
            )),
        };
        cx.notify();
    }

    fn follow(&mut self, mut events: UnboundedReceiver<Event>, cx: &mut Context<Self>) {
        self.events = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let known = this.update(cx, |this, cx| {
                    if event == Event::Ended {
                        this.ended();
                    }
                    cx.notify();
                });
                if known.is_err() {
                    return;
                }
                crate::turns::others_first().await;
            }
        });
    }

    fn ended(&mut self) {
        let state = std::mem::replace(&mut self.state, State::Waiting);
        self.state = match state {
            State::Running(terminal) => State::Ended(terminal),
            other => other,
        };
    }

    fn terminal(&self) -> Option<&Terminal> {
        match &self.state {
            State::Running(terminal) | State::Ended(terminal) => Some(terminal),
            State::Waiting | State::Failed(_) => None,
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        let terminal = self.terminal();
        terminal.map_or_else(String::new, |terminal| terminal.screen().text())
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if !matches!(self.state, State::Running(_)) {
            if key == "enter" {
                cx.stop_propagation();
                self.start(cx);
            }
            return;
        }
        let Some(terminal) = self.terminal() else {
            return;
        };
        if send_key(terminal, &event.keystroke) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal().and_then(Terminal::selected) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (State::Running(terminal), Some(text)) = (&self.state, text) {
            terminal.paste(&text);
            cx.notify();
        }
    }

    fn place(&self, at: Point<Pixels>) -> Option<Place> {
        let Grid { bounds, cell } = self.grid.get()?;
        let column = ((at.x - bounds.left()) / cell).max(0.);
        let line = ((at.y - bounds.top()) / LINE_HEIGHT).max(0.);
        Some(Place {
            line: line as usize,
            column: column as usize,
            right: column.fract() >= 0.5,
        })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let what = match event.click_count {
            1 => Select::Characters,
            2 => Select::Words,
            _ => Select::Lines,
        };
        if let (Some(place), Some(terminal)) = (self.place(event.position), self.terminal()) {
            terminal.select(place, what);
            self.selecting = true;
            cx.notify();
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        // The button was released outside.
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        if let (Some(place), Some(terminal)) = (self.place(event.position), self.terminal()) {
            terminal.select_to(place);
            cx.notify();
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.scrolled += event.delta.pixel_delta(LINE_HEIGHT).y;
        let lines = (self.scrolled / LINE_HEIGHT).trunc();
        if lines != 0. {
            self.scrolled -= LINE_HEIGHT * lines;
            if let Some(terminal) = self.terminal() {
                terminal.scroll(lines as i32);
            }
            cx.notify();
        }
    }

    /// Fits the shell into the space it has, and returns what it shows.
    fn layout(&self, bounds: Bounds<Pixels>, cell: Pixels) -> Option<Screen> {
        self.grid.set(Some(Grid { bounds, cell }));
        let terminal = self.terminal()?;
        terminal.resize(Size {
            columns: (bounds.size.width / cell) as u16,
            lines: (bounds.size.height / LINE_HEIGHT) as u16,
        });
        Some(terminal.screen())
    }

    fn message(&self) -> Option<String> {
        match &self.state {
            State::Ended(_) => Some("The shell has ended.".into()),
            State::Failed(message) => Some(message.clone()),
            State::Waiting | State::Running(_) => None,
        }
    }
}

/// Whether the key means something else than the letter on it.
fn send_key(terminal: &Terminal, keystroke: &Keystroke) -> bool {
    let key = keystroke.key.as_str();
    let held = keystroke.modifiers;
    if held.platform {
        // As in the other fields of macOS: to the ends of the line.
        let letter = match key {
            "left" => "a",
            "right" => "e",
            "backspace" => "u",
            _ => return false,
        };
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        return cfg!(target_os = "macos") && terminal.key(letter, control);
    }
    let named = key.chars().count() > 1 && key != "space";
    // Many keyboards need Alt or AltGr for letters like @ and {.
    let typed = keystroke.key_char.is_some() && (!held.control || held.alt);
    if !named && typed {
        return false;
    }
    let modifiers = Modifiers {
        shift: held.shift,
        alt: held.alt,
        control: held.control,
    };
    terminal.key(key, modifiers)
}

impl Focusable for ShellView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Text comes this way, so that accents and other languages work.
impl EntityInputHandler for ShellView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let length = self.marked.encode_utf16().count();
        (length > 0).then_some(0..length)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        if let State::Running(terminal) = &self.state {
            terminal.write(text.to_owned().into_bytes());
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        text.clone_into(&mut self.marked);
        cx.notify();
    }

    /// Where the system shows its list of letters.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cell = self.grid.get()?.cell;
        let cursor = self.terminal()?.screen().cursor?;
        Some(cell_bounds(bounds, cell, cursor.line, cursor.column, 1))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for ShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.state, State::Waiting) && self.folder.is_some() {
            // Also if the project changed while the terminal was in view.
            cx.defer_in(window, |this, _, cx| this.open(cx));
        }
        let view = cx.entity();
        let focused = self.is_focused(window);
        let bar = self.message().map(|message| {
            h_flex()
                .flex_none()
                .px_4()
                .py_1()
                .gap_3()
                .text_size(px(12.5))
                .text_color(cx.theme().muted_foreground)
                .child(message)
                .child(
                    Button::new("start-shell")
                        .outline()
                        .xsmall()
                        .label("Start again")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start(cx);
                            this.focus.focus(window, cx);
                        })),
                )
        });
        let has_selection = self.terminal().and_then(Terminal::selected).is_some();
        let menu_view = view.clone();
        v_flex()
            .id("shell")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .children(bar)
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| this.mouse_down(event, window, cx)),
            )
            .on_mouse_move(cx.listener(|this, event, _, cx| this.mouse_move(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_scroll(cx.listener(|this, event, _, cx| this.scroll(event, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_4()
                    .pb_1()
                    .cursor_text()
                    .child(grid(view, focused)),
            )
            .context_menu(move |menu, _, _| {
                let item = |label, run: fn(&mut ShellView, &mut Context<ShellView>)| {
                    let view = menu_view.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| view.update(cx, run))
                };
                menu.when(has_selection, |menu| {
                    menu.item(item("Copy", ShellView::copy))
                })
                .item(item("Paste", ShellView::paste))
                .item(PopupMenuItem::separator())
                .item(item("Start a new shell", ShellView::start))
            })
    }
}

fn cell_bounds(
    bounds: Bounds<Pixels>,
    cell: Pixels,
    line: usize,
    column: usize,
    columns: usize,
) -> Bounds<Pixels> {
    let origin = bounds.origin + point(cell * column as f32, LINE_HEIGHT * line as f32);
    Bounds::new(origin, size(cell * columns as f32, LINE_HEIGHT))
}

fn grid(view: Entity<ShellView>, focused: bool) -> impl IntoElement {
    let layout_view = view.clone();
    canvas(
        move |bounds, window, cx| {
            let text = window.text_system();
            let id = text.resolve_font(&font(mono(cx)));
            let cell = text.em_advance(id, FONT_SIZE).unwrap_or(px(7.5));
            let shell = layout_view.read(cx);
            let screen = shell.layout(bounds, cell);
            screen.map(|screen| (screen, cell, shell.marked.clone()))
        },
        move |bounds, content, window, cx| {
            let focus = view.read(cx).focus.clone();
            window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
            if let Some((screen, cell, marked)) = content {
                let paint = Paint { bounds, cell };
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint.screen(&screen, focused, &marked, window, cx);
                });
            }
        },
    )
    .size_full()
}

struct Paint {
    bounds: Bounds<Pixels>,
    cell: Pixels,
}

impl Paint {
    fn screen(
        &self,
        screen: &Screen,
        focused: bool,
        marked: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (line, runs) in screen.lines.iter().enumerate() {
            for run in runs {
                self.background(line, run, window, cx);
            }
            for run in runs {
                self.text(line, run, None, window, cx);
            }
        }
        let Some(cursor) = screen.cursor else { return };
        let color = cx.theme().primary;
        let mut place = cell_bounds(self.bounds, self.cell, cursor.line, cursor.column, 1);
        match cursor.shape {
            Shape::Beam => place.size.width = px(2.),
            Shape::Underline => {
                place.origin.y += LINE_HEIGHT - px(2.);
                place.size.height = px(2.);
            }
            Shape::Block => {}
        }
        if !focused {
            window.paint_quad(outline(place, color, BorderStyle::Solid));
        } else {
            window.paint_quad(fill(place, color));
            if cursor.shape == Shape::Block {
                self.under_cursor(screen, cursor.line, cursor.column, window, cx);
            }
        }
        if !marked.is_empty() {
            let place = cell_bounds(self.bounds, self.cell, cursor.line, cursor.column, 1);
            let style = TextRun {
                len: marked.len(),
                font: font(mono(cx)),
                color: cx.theme().foreground,
                background_color: Some(cx.theme().background),
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..UnderlineStyle::default()
                }),
                strikethrough: None,
            };
            paint(marked.to_owned(), style, None, place.origin, window, cx);
        }
    }

    /// The letter in the block, which would be invisible in its own color.
    fn under_cursor(
        &self,
        screen: &Screen,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        let runs = screen.lines.get(line).into_iter().flatten();
        let mut runs = runs.filter(|run| !run.wide && run.text.chars().count() == run.columns);
        let Some(run) = runs.find(|run| (run.column..run.column + run.columns).contains(&column))
        else {
            return;
        };
        let letter = run.text.chars().nth(column - run.column);
        let letter = Run {
            column,
            columns: 1,
            text: letter.into_iter().collect(),
            ..run.clone()
        };
        let color = cx.theme().primary_foreground;
        self.text(line, &letter, Some(color), window, cx);
    }

    fn background(&self, line: usize, run: &Run, window: &mut Window, cx: &App) {
        let color = if run.style.selected {
            cx.theme().selection
        } else if run.style.background == Color::Background {
            return;
        } else {
            color(run.style.background, cx)
        };
        let place = cell_bounds(self.bounds, self.cell, line, run.column, run.columns);
        window.paint_quad(fill(place, color));
    }

    fn text(&self, line: usize, run: &Run, over: Option<Hsla>, window: &mut Window, cx: &mut App) {
        let style = run.style;
        let mut font = font(mono(cx));
        if style.bold {
            font.weight = FontWeight::BOLD;
        }
        if style.italic {
            font.style = FontStyle::Italic;
        }
        let color = over.unwrap_or_else(|| {
            let color = color(style.text, cx);
            if style.dim { color.opacity(0.6) } else { color }
        });
        let text = TextRun {
            len: run.text.len(),
            font,
            color,
            background_color: None,
            underline: style.underline.then(|| UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            }),
            strikethrough: style.strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                ..StrikethroughStyle::default()
            }),
        };
        let place = cell_bounds(self.bounds, self.cell, line, run.column, run.columns);
        // Letters of other fonts must not move those after them.
        let width = if run.wide { self.cell * 2. } else { self.cell };
        paint(
            run.text.clone(),
            text,
            Some(width),
            place.origin,
            window,
            cx,
        );
    }
}

fn paint(
    text: String,
    style: TextRun,
    width: Option<Pixels>,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let line = window
        .text_system()
        .shape_line(text.into(), FONT_SIZE, &[style], width);
    line.paint_background(origin, LINE_HEIGHT, TextAlign::Left, None, window, cx)
        .ok();
    line.paint(origin, LINE_HEIGHT, TextAlign::Left, None, window, cx)
        .ok();
}

fn color(color: Color, cx: &App) -> Hsla {
    let theme = cx.theme();
    let dark = theme.is_dark();
    match color {
        Color::Text => theme.foreground,
        Color::Background => theme.background,
        Color::Rgb(red, green, blue) => rgb(u32::from_be_bytes([0, red, green, blue])).into(),
        // Black and white exist to stand out from each other. Both must stay
        // readable on the background of the theme.
        Color::Theme(0) if dark => theme.border,
        Color::Theme(0) => theme.foreground,
        Color::Theme(7 | 15) if dark => theme.foreground,
        Color::Theme(7 | 8 | 15) => theme.muted_foreground,
        Color::Theme(index) => match index % 8 {
            1 => theme.red,
            2 => theme.green,
            3 => theme.yellow,
            4 => theme.blue,
            5 => theme.magenta,
            _ => theme.cyan,
        },
    }
}
