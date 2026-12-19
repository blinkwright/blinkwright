//! Breakpoints by file. They belong to the project, not to an open tab, and
//! follow their line while the text above it changes.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use api::BreakpointState;
use gpui_kit::component::input::InputEdit;

type Lines = BTreeMap<usize, bool>;

/// Rows count from 0. The value tells whether the breakpoint is enabled.
#[derive(Default)]
pub struct Breakpoints {
    files: BTreeMap<PathBuf, Lines>,
    /// Every file that has or had breakpoints, because the engine has to know
    /// about the last removed one too.
    touched: BTreeSet<PathBuf>,
    /// What the engine says. Lines count from 1.
    states: HashMap<(PathBuf, u32), BreakpointState>,
    changes: usize,
}

impl Breakpoints {
    /// Counts what the user changes. Lines that only move with the text do not
    /// count, because the compiled program still has the old lines.
    pub fn changes(&self) -> usize {
        self.changes
    }

    fn changed(&mut self) {
        self.changes += 1;
        self.touched.extend(self.files.keys().cloned());
    }

    pub fn toggle(&mut self, path: &Path, row: usize) {
        let lines = self.files.entry(path.into()).or_default();
        if lines.remove(&row).is_none() {
            lines.insert(row, true);
        }
        self.changed();
    }

    pub fn set_enabled(&mut self, path: &Path, row: usize, enabled: bool) {
        let lines = self.files.get_mut(path);
        if let Some(state) = lines.and_then(|lines| lines.get_mut(&row)) {
            *state = enabled;
            self.changed();
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.changed();
    }

    /// Starts with another project.
    pub fn reset(&mut self) {
        *self = Self {
            changes: self.changes,
            ..Self::default()
        };
    }

    /// Lines of all files, counting from 1, for the engine.
    pub fn enabled_lines(&self) -> Vec<(PathBuf, Vec<u32>)> {
        let lines = |path: &PathBuf| {
            let rows = self.in_file(path).filter(|(_, enabled)| *enabled);
            rows.map(|(row, _)| row as u32 + 1).collect()
        };
        let files = self.touched.iter();
        files.map(|path| (path.clone(), lines(path))).collect()
    }

    /// Takes over breakpoints that were set before this window opened. Returns
    /// whether there were any.
    pub fn adopt(&mut self, found: &[api::Breakpoint]) -> bool {
        if self.files.values().any(|lines| !lines.is_empty()) || found.is_empty() {
            return false;
        }
        for breakpoint in found.iter().filter(|b| b.line > 0) {
            let lines = self.files.entry(breakpoint.file.clone()).or_default();
            lines.insert(breakpoint.line as usize - 1, true);
        }
        self.changed();
        true
    }

    /// Returns whether something is new.
    pub fn set_states(&mut self, all: Vec<api::Breakpoint>) -> bool {
        let states = all.into_iter().map(|b| ((b.file, b.line), b.state));
        let states: HashMap<_, _> = states.collect();
        let new = states != self.states;
        self.states = states;
        new
    }

    /// `None` as long as the engine knows nothing about it.
    pub fn state(&self, path: &Path, row: usize) -> Option<&BreakpointState> {
        self.states.get(&(path.to_owned(), row as u32 + 1))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, usize, bool)> {
        self.files
            .iter()
            .flat_map(|(path, lines)| lines.iter().map(|(row, on)| (path.as_path(), *row, *on)))
    }

    pub fn in_file(&self, path: &Path) -> impl Iterator<Item = (usize, bool)> {
        self.files
            .get(path)
            .into_iter()
            .flat_map(|lines| lines.iter().map(|(row, enabled)| (*row, *enabled)))
    }

    /// Returns whether a breakpoint moved.
    pub fn edited(&mut self, path: &Path, edit: &InputEdit) -> bool {
        let Some(lines) = self.files.get_mut(path) else {
            return false;
        };
        let start = (edit.start_position.row, edit.start_position.column);
        let (old_end, new_end) = (edit.old_end_position.row, edit.new_end_position.row);
        let moved: Lines = lines
            .iter()
            .filter_map(|(&row, &enabled)| {
                let row = if row > old_end || (row == old_end && start == (row, 0)) {
                    row - old_end + new_end
                } else if row <= start.0 {
                    row
                } else if row == old_end {
                    new_end
                } else {
                    return None;
                };
                Some((row, enabled))
            })
            .collect();
        let changed = moved != *lines;
        *lines = moved;
        changed
    }

    /// Follows a renamed file or folder.
    pub fn renamed(&mut self, old: &Path, new: &Path) {
        self.files = std::mem::take(&mut self.files)
            .into_iter()
            .map(|(path, lines)| match path.strip_prefix(old) {
                Ok(rest) if rest.as_os_str().is_empty() => (new.into(), lines),
                Ok(rest) => (new.join(rest), lines),
                Err(_) => (path, lines),
            })
            .collect();
        self.changed();
    }

    pub fn removed(&mut self, path: &Path) {
        self.files.retain(|file, _| !file.starts_with(path));
        self.changed();
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Point;

    use super::*;

    fn rows_after(edit: ((usize, usize), (usize, usize), (usize, usize))) -> Vec<usize> {
        let path = Path::new("/a.c");
        let mut breakpoints = Breakpoints::default();
        breakpoints.toggle(path, 5);
        breakpoints.toggle(path, 8);
        let point = |(row, column)| Point { row, column };
        breakpoints.edited(
            path,
            &InputEdit {
                start_byte: 0,
                old_end_byte: 0,
                new_end_byte: 0,
                start_position: point(edit.0),
                old_end_position: point(edit.1),
                new_end_position: point(edit.2),
            },
        );
        breakpoints.in_file(path).map(|(row, _)| row).collect()
    }

    #[test]
    fn breakpoints_follow_their_line() {
        // Two lines added above, inside and below the first breakpoint.
        assert_eq!(rows_after(((2, 4), (2, 4), (4, 0))), [7, 10]);
        assert_eq!(rows_after(((5, 0), (5, 0), (7, 0))), [7, 10]);
        assert_eq!(rows_after(((5, 9), (5, 9), (7, 0))), [5, 10]);
        // Line 5 removed, then a range that only ends at line 8.
        assert_eq!(rows_after(((4, 3), (6, 0), (4, 3))), [6]);
        assert_eq!(rows_after(((6, 0), (8, 0), (6, 0))), [5, 6]);
        // Typing inside a line moves nothing.
        assert_eq!(rows_after(((5, 2), (5, 2), (5, 3))), [5, 8]);
    }

    #[test]
    fn breakpoints_follow_a_renamed_folder() {
        let mut breakpoints = Breakpoints::default();
        breakpoints.toggle(Path::new("/src/a.c"), 1);
        breakpoints.toggle(Path::new("/srcs/b.c"), 2);
        breakpoints.renamed(Path::new("/src"), Path::new("/app"));
        let files: Vec<_> = breakpoints.iter().map(|(path, ..)| path).collect();
        assert_eq!(files, [Path::new("/app/a.c"), Path::new("/srcs/b.c")]);
        breakpoints.removed(Path::new("/app"));
        assert_eq!(breakpoints.iter().count(), 1);
        // The engine still hears about the old files, without lines.
        let lines = breakpoints.enabled_lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines.iter().filter(|(_, lines)| lines.is_empty()).count(),
            2
        );
    }
}
