//! Limit what remains in memory between assistant requests.
use std::collections::VecDeque;

use api::Sample;

const MAX_LINES: usize = 5000;
const MAX_LOG: usize = 2 * 1024 * 1024;
const MAX_LINE: usize = 64 * 1024;
const MAX_BUILD: usize = 1024 * 1024;
const MAX_RECORDING: usize = 32 * 1024 * 1024;
const CUT: &str = "[earlier text omitted] ";

/// Drop a block at a time so an unterminated stream does not shift the
/// entire buffer for each incoming character.
fn append(tail: &mut String, text: &str, limit: usize) {
    if tail.len() + text.len() <= limit {
        tail.push_str(text);
        return;
    }
    let keep = limit / 2;
    if text.len() >= keep {
        tail.clear();
        tail.push_str(CUT);
        tail.push_str(&text[text.ceil_char_boundary(text.len() - keep)..]);
    } else {
        let start = tail.ceil_char_boundary(tail.len() + text.len() - keep);
        tail.replace_range(..start, CUT);
        tail.push_str(text);
    }
}

#[derive(Default)]
pub(super) struct History {
    lines: VecDeque<String>,
    bytes: usize,
    skipped: usize,
    partial: String,
    build: String,
}

impl History {
    pub fn output(&mut self, text: &str) {
        append(&mut self.build, text, MAX_BUILD);
    }

    pub fn take_output(&mut self) -> String {
        std::mem::take(&mut self.build)
    }

    pub fn text(&mut self, text: &str) {
        for part in text.split_inclusive('\n') {
            if let Some(end) = part.strip_suffix('\n') {
                append(&mut self.partial, end, MAX_LINE);
                let line = std::mem::take(&mut self.partial);
                self.line(line.trim_end());
            } else {
                append(&mut self.partial, part, MAX_LINE);
            }
        }
    }

    pub fn line(&mut self, text: &str) {
        let mut line = String::new();
        append(&mut line, text, MAX_LINE);
        self.bytes += line.len();
        self.lines.push_back(line);
        while self.lines.len() > MAX_LINES || self.bytes > MAX_LOG {
            self.bytes -= self.lines.pop_front().unwrap().len();
            self.skipped = self.skipped.saturating_add(1);
        }
    }

    pub fn gap(&mut self, count: u64) {
        self.partial.clear();
        let warning = format!("Engine skipped {count} events. Reduce the data rate.");
        self.output(&warning);
        self.output("\n");
        self.line(&warning);
    }

    pub fn take_log(&mut self, most: usize) -> (Vec<String>, usize) {
        let excess = self.lines.len().saturating_sub(most);
        let skipped = std::mem::take(&mut self.skipped).saturating_add(excess);
        self.bytes = 0;
        (self.lines.drain(..).skip(excess).collect(), skipped)
    }
}

#[derive(Default)]
pub(super) struct Recording {
    points: Vec<Sample>,
    bytes: usize,
    pub incomplete: bool,
}

impl Recording {
    pub fn extend(&mut self, points: Vec<Sample>) {
        for point in points {
            self.bytes += size_of::<Sample>() + size_of_val(point.values.as_slice());
            if self.bytes > MAX_RECORDING {
                self.incomplete = true;
                break;
            }
            self.points.push(point);
        }
    }

    pub fn finish(self) -> Result<Vec<Sample>, String> {
        if self.incomplete {
            return Err("Incomplete recording. Reduce the rate, duration or number of variables and try again.".into());
        }
        Ok(self.points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_recent_utf8_and_counts_omitted_lines() {
        let mut history = History::default();
        history.text(&"Δ".repeat(MAX_LINE));
        history.text("λ\r\nnext");
        let (lines, skipped) = history.take_log(1);
        assert_eq!(skipped, 0);
        assert!(lines[0].starts_with(CUT) && lines[0].ends_with('λ'));
        history.text(" line\n");
        assert_eq!(history.take_log(1).0, ["next line"]);
        let full = "a".repeat(MAX_LINE);
        for _ in 0..100 {
            history.line(&full);
        }
        assert!(history.bytes <= MAX_LOG);
        assert_eq!(history.take_log(3).1, 97);
        assert_eq!(history.take_log(3).1, 0);
        history.output(&"🙂".repeat(MAX_BUILD / 4));
        history.output("final error");
        let output = history.take_output();
        assert!(output.len() <= MAX_BUILD && output.ends_with("final error"));
    }

    #[test]
    fn reports_gaps_without_joining_fragments() {
        let mut history = History::default();
        history.text("before");
        history.gap(42);
        history.text("after\n");
        let lines = history.take_log(10).0;
        assert!(lines[0].contains("42"));
        assert_eq!(lines[1], "after");
    }

    #[test]
    fn refuses_statistics_when_over_budget() {
        let mut recording = Recording {
            bytes: MAX_RECORDING,
            ..Default::default()
        };
        recording.extend(vec![Sample {
            time: 0.0,
            values: vec![Some(1.0)],
        }]);
        assert!(recording.finish().is_err());
    }
}
