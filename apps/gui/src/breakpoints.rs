//! Breakpoints by file. They belong to the project, not to an open tab, and
//! follow their line while the text above it changes.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use api::{BreakpointState, LineBreakpoint, Rule, Watchpoint, WatchpointStatus};
use gpui_kit::component::input::InputEdit;

use crate::desk::{Desk, SavedBreakpoint, SavedVariable};

#[derive(Clone, Debug, PartialEq)]
struct Line {
    enabled: bool,
    rule: Rule,
}

/// Rows count from 0.
type Lines = BTreeMap<usize, Line>;

/// A variable that stops the program.
#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub watchpoint: Watchpoint,
    pub enabled: bool,
}

#[derive(Default)]
pub struct Breakpoints {
    files: BTreeMap<PathBuf, Lines>,
    /// Every file that has or had breakpoints, because the engine has to know
    /// about the last removed one too.
    touched: BTreeSet<PathBuf>,
    variables: Vec<Variable>,
    /// What the engine says, with the number of hits. Lines count from 1.
    states: HashMap<(PathBuf, u32), (BreakpointState, u32)>,
    variable_states: Vec<WatchpointStatus>,
    changes: usize,
    /// Only remembered from the last time. What the engine knows is newer.
    remembered: bool,
}

impl Breakpoints {
    /// Counts what the user changes. Lines that only move with the text do not
    /// count, because the compiled program still has the old lines.
    pub fn changes(&self) -> usize {
        self.changes
    }

    fn changed(&mut self) {
        self.changes += 1;
        self.remembered = false;
        self.touched.extend(self.files.keys().cloned());
    }

    pub fn toggle(&mut self, path: &Path, row: usize) {
        let lines = self.files.entry(path.into()).or_default();
        if lines.remove(&row).is_none() {
            let rule = Rule::default();
            let enabled = true;
            lines.insert(row, Line { enabled, rule });
        }
        self.changed();
    }

    pub fn rule(&self, path: &Path, row: usize) -> Option<&Rule> {
        Some(&self.files.get(path)?.get(&row)?.rule)
    }

    pub fn set_rule(&mut self, path: &Path, row: usize, rule: Rule) {
        let lines = self.files.entry(path.into()).or_default();
        let enabled = true;
        lines.insert(row, Line { enabled, rule });
        self.changed();
    }

    pub fn variables(&self) -> &[Variable] {
        &self.variables
    }

    /// Replaces `old`, or adds a new one. A variable is there only once.
    pub fn set_variable(&mut self, old: Option<&Watchpoint>, new: Watchpoint) {
        let same = |known: &Variable| {
            Some(&known.watchpoint) == old || known.watchpoint.expression == new.expression
        };
        let index = self.variables.iter().position(same);
        self.variables.retain(|known| !same(known));
        let index = index.map_or(self.variables.len(), |i| i.min(self.variables.len()));
        let variable = Variable {
            watchpoint: new,
            enabled: true,
        };
        self.variables.insert(index, variable);
        self.changed();
    }

    pub fn enable_variable(&mut self, expression: &str, enabled: bool) {
        for variable in &mut self.variables {
            if variable.watchpoint.expression == expression {
                variable.enabled = enabled;
            }
        }
        self.changed();
    }

    pub fn remove_variable(&mut self, expression: &str) {
        self.variables
            .retain(|known| known.watchpoint.expression != expression);
        self.changed();
    }

    pub fn enabled_variables(&self) -> Vec<Watchpoint> {
        let enabled = self.variables.iter().filter(|known| known.enabled);
        enabled.map(|known| known.watchpoint.clone()).collect()
    }

    pub fn variable_state(&self, watchpoint: &Watchpoint) -> Option<&WatchpointStatus> {
        let mut states = self.variable_states.iter();
        states.find(|status| status.watchpoint == *watchpoint)
    }

    /// Returns whether something is new.
    pub fn set_variable_states(&mut self, all: Vec<WatchpointStatus>) -> bool {
        let new = all != self.variable_states;
        self.variable_states = all;
        new
    }

    pub fn set_enabled(&mut self, path: &Path, row: usize, enabled: bool) {
        let lines = self.files.get_mut(path);
        if let Some(line) = lines.and_then(|lines| lines.get_mut(&row)) {
            line.enabled = enabled;
            self.changed();
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.variables.clear();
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
    pub fn enabled_lines(&self) -> Vec<(PathBuf, Vec<LineBreakpoint>)> {
        let lines = |path: &PathBuf| {
            let lines = self.files.get(path).into_iter().flatten();
            let enabled = lines.filter(|(_, line)| line.enabled);
            let wanted = enabled.map(|(row, line)| LineBreakpoint {
                line: *row as u32 + 1,
                rule: line.rule.clone(),
            });
            wanted.collect()
        };
        let files = self.touched.iter();
        files.map(|path| (path.clone(), lines(path))).collect()
    }

    /// Takes over breakpoints that were set before this window opened. Returns
    /// whether there were any.
    pub fn adopt(&mut self, found: &[api::Breakpoint]) -> bool {
        let has_own = self.files.values().any(|lines| !lines.is_empty());
        if (has_own && !self.remembered) || found.is_empty() {
            return false;
        }
        self.files.clear();
        for breakpoint in found.iter().filter(|b| b.line > 0) {
            let lines = self.files.entry(breakpoint.file.clone()).or_default();
            let line = Line {
                enabled: true,
                rule: breakpoint.rule.clone(),
            };
            lines.insert(breakpoint.line as usize - 1, line);
        }
        let remembered = self.remembered;
        self.changed();
        self.remembered = remembered;
        true
    }

    /// The same for variables.
    pub fn adopt_variables(&mut self, found: &[WatchpointStatus]) -> bool {
        if (!self.variables.is_empty() && !self.remembered) || found.is_empty() {
            return false;
        }
        self.variables.clear();
        let found = found.iter().map(|status| Variable {
            watchpoint: status.watchpoint.clone(),
            enabled: true,
        });
        self.variables.extend(found);
        self.changed();
        true
    }

    /// For the next time that this project opens.
    pub fn remember(&self, desk: &mut Desk) {
        let lines = self.files.iter().flat_map(|(path, lines)| {
            let file = desk.shorten(path);
            lines.iter().map(move |(row, line)| SavedBreakpoint {
                file: file.clone(),
                enabled: line.enabled,
                at: LineBreakpoint {
                    line: *row as u32 + 1,
                    rule: line.rule.clone(),
                },
            })
        });
        let lines = lines.collect();
        desk.breakpoints = lines;
        let variables = self.variables.iter().map(|variable| SavedVariable {
            enabled: variable.enabled,
            watchpoint: variable.watchpoint.clone(),
        });
        desk.variables = variables.collect();
    }

    /// Sets what was there the last time.
    pub fn restore(&mut self, desk: &Desk) {
        for saved in desk.breakpoints.iter().filter(|saved| saved.at.line > 0) {
            if let Some(path) = desk.find(&saved.file) {
                let line = Line {
                    enabled: saved.enabled,
                    rule: saved.at.rule.clone(),
                };
                let lines = self.files.entry(path).or_default();
                lines.insert(saved.at.line as usize - 1, line);
            }
        }
        let variables = desk.variables.iter().map(|saved| Variable {
            watchpoint: saved.watchpoint.clone(),
            enabled: saved.enabled,
        });
        self.variables = variables.collect();
        self.changed();
        self.remembered = true;
    }

    /// Whether the engine has to be asked first.
    pub fn is_remembered(&self) -> bool {
        self.remembered
    }

    /// The engine has told what it knows.
    pub fn settle(&mut self) {
        self.remembered = false;
    }

    /// Returns whether something is new.
    pub fn set_states(&mut self, all: Vec<api::Breakpoint>) -> bool {
        let states = all
            .into_iter()
            .map(|b| ((b.file, b.line), (b.state, b.hits)));
        let states: HashMap<_, _> = states.collect();
        let new = states != self.states;
        self.states = states;
        new
    }

    /// `None` as long as the engine knows nothing about it.
    pub fn state(&self, path: &Path, row: usize) -> Option<&BreakpointState> {
        self.known(path, row).map(|(state, _)| state)
    }

    /// How many times the program was there.
    pub fn hits(&self, path: &Path, row: usize) -> u32 {
        self.known(path, row).map_or(0, |(_, hits)| *hits)
    }

    fn known(&self, path: &Path, row: usize) -> Option<&(BreakpointState, u32)> {
        self.states.get(&(path.to_owned(), row as u32 + 1))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, usize, bool)> {
        self.files.iter().flat_map(|(path, lines)| {
            lines
                .iter()
                .map(|(row, line)| (path.as_path(), *row, line.enabled))
        })
    }

    pub fn in_file(&self, path: &Path) -> impl Iterator<Item = (usize, bool)> {
        self.files
            .get(path)
            .into_iter()
            .flat_map(|lines| lines.iter().map(|(row, line)| (*row, line.enabled)))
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
            .filter_map(|(&row, line)| {
                let row = if row > old_end || (row == old_end && start == (row, 0)) {
                    row - old_end + new_end
                } else if row <= start.0 {
                    row
                } else if row == old_end {
                    new_end
                } else {
                    return None;
                };
                Some((row, line.clone()))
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
    fn a_variable_is_there_only_once() {
        let watch = |expression: &str| Watchpoint {
            expression: expression.into(),
            ..Watchpoint::default()
        };
        let mut breakpoints = Breakpoints::default();
        breakpoints.set_variable(None, watch("a"));
        breakpoints.set_variable(None, watch("b"));
        breakpoints.set_variable(Some(&watch("a")), watch("c"));
        breakpoints.set_variable(None, watch("b"));
        breakpoints.enable_variable("b", false);
        assert_eq!(breakpoints.enabled_variables(), [watch("c")]);
        breakpoints.remove_variable("c");
        assert_eq!(breakpoints.variables().len(), 1);
    }

    #[test]
    fn a_rule_follows_its_line() {
        let path = Path::new("/a.c");
        let mut breakpoints = Breakpoints::default();
        let rule = Rule {
            condition: "now > 3".into(),
            ..Rule::default()
        };
        breakpoints.set_rule(path, 4, rule.clone());
        breakpoints.renamed(path, Path::new("/b.c"));
        assert_eq!(breakpoints.rule(Path::new("/b.c"), 4), Some(&rule));
        let lines = breakpoints.enabled_lines();
        assert_eq!(lines[1].1[0].rule, rule);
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
