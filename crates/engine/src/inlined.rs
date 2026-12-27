//! Functions that the compiler has put into others. Where one of them begins,
//! the program is also still at the line that calls it, and that is what the
//! user expects to see.

use api::Reason;
use symbols::Program;

use crate::{rules::Key, session::Session};

impl Session {
    /// How many inlined functions the user does not see at this place.
    pub(crate) fn hidden_at(&self, pc: u32) -> usize {
        let (place, count) = self.hidden;
        if place == pc { count } else { 0 }
    }

    /// How many of them to hide at a new place. A breakpoint inside of one shows
    /// the file where it was set.
    pub(crate) fn not_begun(&self, program: &Program, pc: u32, reason: Reason) -> usize {
        let begins = program.inline_begins(pc);
        let Some(marks) = self.marks.get(&pc).filter(|_| reason == Reason::Breakpoint) else {
            return begins;
        };
        let is_marked = |hidden: usize, same_line: bool| {
            let Some(shown) = program.outer_location(pc, hidden) else {
                return false;
            };
            marks.iter().any(|mark| match &mark.key {
                Key::Line(file, line) => {
                    file.file_name() == shown.file.file_name()
                        && (!same_line || *line == shown.line)
                }
                Key::Data(..) => false,
            })
        };
        // A breakpoint at a line without code is at the next one that has some.
        let find = |same_line| {
            (0..=begins)
                .rev()
                .find(|hidden| is_marked(*hidden, same_line))
        };
        find(true).or_else(|| find(false)).unwrap_or(begins)
    }
}
