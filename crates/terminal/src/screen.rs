//! What is visible, in pieces that are easy to draw.

use alacritty_terminal::{
    event::EventListener,
    grid::Dimensions as _,
    term::{
        Term,
        cell::{Cell, Flags},
        point_to_viewport,
    },
    vte::ansi::{Color as Inner, CursorShape, NamedColor},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Text,
    Background,
    /// One of the 16 that belong to the theme: 8 normal and 8 bright ones.
    Theme(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub text: Color,
    pub background: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub selected: bool,
}

/// Characters in one line that look the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub column: usize,
    /// How many columns it takes.
    pub columns: usize,
    pub text: String,
    pub style: Style,
    /// Each character takes two columns.
    pub wide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub column: usize,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub lines: Vec<Vec<Run>>,
    /// `None` if it is hidden or not in view.
    pub cursor: Option<Cursor>,
    /// How many lines of the past are below the view.
    pub scrolled: usize,
    /// How many lines of the past there are.
    pub history: usize,
}

impl Screen {
    pub(crate) fn read<T: EventListener>(term: &Term<T>) -> Self {
        let content = term.renderable_content();
        let scrolled = content.display_offset;
        let mut lines = vec![Vec::new(); term.screen_lines()];
        for cell in content.display_iter {
            let Some(place) = point_to_viewport(scrolled, cell.point) else {
                continue;
            };
            let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            if cell.flags.intersects(spacers) {
                continue;
            }
            let selection = content.selection.as_ref();
            let selected = selection.is_some_and(|range| range.contains(cell.point));
            if let Some(line) = lines.get_mut(place.line) {
                add(line, place.column.0, cell.cell, selected);
            }
        }
        for line in &mut lines {
            while line.last().is_some_and(is_empty) {
                line.pop();
            }
        }
        let shape = match content.cursor.shape {
            CursorShape::Hidden => None,
            CursorShape::Beam => Some(Shape::Beam),
            CursorShape::Underline => Some(Shape::Underline),
            CursorShape::Block | CursorShape::HollowBlock => Some(Shape::Block),
        };
        let place = point_to_viewport(scrolled, content.cursor.point);
        let place = place.filter(|place| place.line < lines.len());
        let cursor = shape.zip(place).map(|(shape, place)| Cursor {
            line: place.line,
            column: place.column.0,
            shape,
        });
        Self {
            lines,
            cursor,
            scrolled,
            history: term.history_size(),
        }
    }

    /// The text without its looks.
    pub fn text(&self) -> String {
        let line = |runs: &Vec<Run>| {
            let mut text = String::new();
            let mut column = 0;
            for run in runs {
                text.extend(std::iter::repeat_n(' ', run.column - column));
                text.push_str(&run.text);
                column = run.column + run.columns;
            }
            text.trim_end().to_owned()
        };
        let lines: Vec<_> = self.lines.iter().map(line).collect();
        lines.join("\n").trim_end().to_owned()
    }
}

fn is_empty(run: &Run) -> bool {
    let style = run.style;
    let plain = !style.selected && !style.underline && !style.strike;
    plain && style.background == Color::Background && run.text.trim().is_empty()
}

fn add(line: &mut Vec<Run>, column: usize, cell: &Cell, selected: bool) {
    let style = style(cell, selected);
    let wide = cell.flags.contains(Flags::WIDE_CHAR);
    let hidden = cell.flags.contains(Flags::HIDDEN);
    let letter = if hidden || cell.c.is_control() {
        ' '
    } else {
        cell.c
    };
    // Accents that belong to the character. Each such character is alone, so
    // that all others stay in their columns.
    let marks = cell.zerowidth().filter(|_| !hidden).unwrap_or_default();
    let columns = if wide { 2 } else { 1 };
    let alone = |text: &str, columns: usize| text.chars().count() != columns;
    if let Some(last) = line.last_mut()
        && marks.is_empty()
        && !wide
        && !last.wide
        && last.style == style
        && last.column + last.columns == column
        && !alone(&last.text, last.columns)
    {
        last.text.push(letter);
        last.columns += 1;
        return;
    }
    let mut text = String::from(letter);
    text.extend(marks);
    line.push(Run {
        column,
        columns,
        text,
        style,
        wide,
    });
}

fn style(cell: &Cell, selected: bool) -> Style {
    let has = |flag| cell.flags.intersects(flag);
    let mut text = color(cell.fg);
    let mut background = color(cell.bg);
    if has(Flags::INVERSE) {
        std::mem::swap(&mut text, &mut background);
    }
    Style {
        text,
        background,
        bold: has(Flags::BOLD),
        dim: has(Flags::DIM),
        italic: has(Flags::ITALIC),
        underline: has(Flags::ALL_UNDERLINES),
        strike: has(Flags::STRIKEOUT),
        selected,
    }
}

fn color(color: Inner) -> Color {
    match color {
        Inner::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
        Inner::Indexed(index) => indexed(index),
        Inner::Named(NamedColor::Background) => Color::Background,
        // The first 16 names are the colors of the theme, in their order.
        Inner::Named(name) if (name as usize) < 16 => Color::Theme(name as u8),
        Inner::Named(_) => Color::Text,
    }
}

/// The table that all terminals share.
fn indexed(index: u8) -> Color {
    match index {
        0..16 => Color::Theme(index),
        16..232 => {
            let level = |part: u8| if part == 0 { 0 } else { 55 + part * 40 };
            let index = index - 16;
            Color::Rgb(level(index / 36), level(index / 6 % 6), level(index % 6))
        }
        232.. => {
            let gray = 8 + (index - 232) * 10;
            Color::Rgb(gray, gray, gray)
        }
    }
}
