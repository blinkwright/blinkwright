//! Text that grows at its end: messages of the program and of the compiler.

use std::{collections::VecDeque, rc::Rc};

use gpui_kit::{component::ActiveTheme as _, *};

const MOST_LINES: usize = 20_000;
const LONGEST_LINE: usize = 2000;
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
struct Line {
    /// Seconds since the connection.
    time: Option<f32>,
    text: String,
}

#[derive(Clone, Default)]
pub struct Text {
    lines: Rc<VecDeque<Line>>,
    bytes: usize,
    /// The last line has no end yet.
    open: bool,
    scroll: UniformListScrollHandle,
    /// Follows the end while the user has not scrolled up.
    follows: bool,
}

impl Text {
    pub fn new() -> Self {
        Self {
            follows: true,
            ..Self::default()
        }
    }

    pub fn push(&mut self, text: &str, time: Option<f32>) {
        self.follows = self.at_end();
        let text = without_colors(text);
        let lines = Rc::make_mut(&mut self.lines);
        for part in text.split_inclusive('\n') {
            let ended = part.ends_with('\n');
            let mut rest = part.trim_end_matches(['\n', '\r']);
            loop {
                if !self.open {
                    lines.push_back(Line {
                        time,
                        text: String::new(),
                    });
                }
                let line = lines.back_mut().expect("an open line");
                let room = LONGEST_LINE - line.text.len();
                let end = rest.floor_char_boundary(room.min(rest.len()));
                line.text.push_str(&rest[..end]);
                self.bytes += end;
                rest = &rest[end..];
                while self.bytes > MAX_BYTES || lines.len() > MOST_LINES {
                    self.bytes -= lines.pop_front().unwrap().text.len();
                }
                self.open = rest.is_empty() && !ended;
                if rest.is_empty() {
                    break;
                }
            }
        }
        if self.follows {
            self.scroll.scroll_to_bottom();
        }
    }

    /// Never continues the line of somebody else.
    pub fn push_line(&mut self, text: &str, time: Option<f32>) {
        self.open = false;
        self.push(text, time);
    }

    pub fn clear(&mut self) {
        Rc::make_mut(&mut self.lines).clear();
        self.bytes = 0;
        self.open = false;
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn to_text(&self) -> String {
        let lines: Vec<_> = self.lines.iter().map(|line| line.text.as_str()).collect();
        lines.join("\n")
    }

    /// The line that decides how far the view scrolls to the side.
    fn widest(&self) -> Option<usize> {
        let lines = self.lines.iter().enumerate();
        let widest = lines.max_by_key(|(_, line)| line.text.len());
        widest.map(|(index, _)| index)
    }

    fn at_end(&self) -> bool {
        let scroll = &self.scroll.0.borrow().base_handle;
        let (offset, most) = (scroll.offset().y, scroll.max_offset().y);
        -offset + px(30.) >= most
    }
}

/// Removes the color codes that many logging libraries send.
fn without_colors(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("\x1b[") {
        result.push_str(&rest[..start]);
        rest = &rest[start + 2..];
        let end = rest.find(|c: char| ('@'..='~').contains(&c));
        rest = end.map_or("", |end| &rest[end + 1..]);
    }
    result.push_str(rest);
    result
}

pub fn text_view(id: &'static str, text: &Text, cx: &App) -> impl IntoElement + use<> {
    let lines = text.lines.clone();
    let muted = cx.theme().muted_foreground;
    let widest = text.widest();
    uniform_list(id, lines.len(), move |range, _, _| {
        range
            .map(|index| {
                let line = &lines[index];
                div()
                    .flex()
                    .h(px(20.))
                    .px_4()
                    .gap_4()
                    .whitespace_nowrap()
                    .children(line.time.map(|time| {
                        div()
                            .flex_none()
                            .w(px(56.))
                            .text_right()
                            .text_color(muted)
                            .child(format!("{time:.3}"))
                    }))
                    .child(line.text.clone())
            })
            .collect()
    })
    .with_width_from_item(widest)
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .track_scroll(&text.scroll)
    .size_full()
    .font_family(super::mono(cx))
    .text_size(px(12.5))
}

#[cfg(test)]
mod tests {
    use super::{Text, without_colors};

    #[test]
    fn joins_parts_of_a_line() {
        let mut text = Text::new();
        text.push("spe", Some(0.5));
        text.push("ed 3\r\nrea", Some(1.0));
        text.push("dy\n", Some(2.0));
        assert_eq!(text.to_text(), "speed 3\nready");
        let times: Vec<_> = text.lines.iter().map(|line| line.time).collect();
        assert_eq!(times, [Some(0.5), Some(1.0)]);
    }

    #[test]
    fn splits_large_utf8_chunks_and_evicts_old_text() {
        let mut text = Text::new();
        text.push(&"a".repeat(super::LONGEST_LINE - 1), None);
        text.push("🙂end\n", None);
        assert_eq!(text.lines.back().unwrap().text, "🙂end");
        text.push(&"λ".repeat(super::MAX_BYTES), None);
        assert!(text.bytes <= super::MAX_BYTES);
        assert!(
            text.lines
                .iter()
                .all(|l| l.text.len() <= super::LONGEST_LINE)
        );
        assert_eq!(
            text.bytes,
            text.lines.iter().map(|l| l.text.len()).sum::<usize>()
        );
        text.clear();
        assert_eq!(text.bytes, 0);
    }

    #[test]
    fn the_longest_line_decides_the_width() {
        let mut text = Text::new();
        assert_eq!(text.widest(), None);
        text.push("short\nthe longest of them\nmiddle one\n", None);
        assert_eq!(text.widest(), Some(1));
    }

    #[test]
    fn removes_color_codes() {
        assert_eq!(without_colors("a\x1b[1;31mb\x1b[0m c"), "ab c");
        assert_eq!(without_colors("cut \x1b[3"), "cut ");
    }
}
