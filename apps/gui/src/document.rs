//! An open file: its editor and the marks beside the lines.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use api::BreakpointState;
use git::lines::Hunk;
use gpui_kit::{
    component::{
        ActiveTheme as _,
        highlighter::DiagnosticEntry,
        input::{
            EditorState, InputHitArea, LineDecoration, LineDecorationProvider, Position,
            RopeExt as _, ShowDocumentHandler,
        },
    },
    *,
};
use language::lsp_types::{self, Diagnostic};

use crate::{
    assets,
    assistant::{self, Assistant, SharedPath},
    breakpoints::Breakpoints,
    built::Origin,
    calls::SharedCalls,
    files,
    line_edits::{self, LineCommand},
    palette::file_name,
    preferences,
    recovery::Copy,
};

/// Lines of context shown above a line that is brought into view.
const LINES_ABOVE: usize = 10;

type SharedRow = Rc<Cell<Option<usize>>>;
type SharedChanges = Rc<RefCell<Vec<Hunk>>>;

/// The text of the last commit, to mark the lines that differ.
#[derive(Clone)]
pub struct Committed {
    pub text: Arc<str>,
    /// Git stores these lines without the CR of Windows.
    pub converts: bool,
}

pub struct Document {
    path: SharedPath,
    pub editor: Entity<EditorState>,
    pub saved_text: SharedString,
    pub modified: bool,
    /// Why it is only to look at.
    pub read_only: Option<Origin>,
    pub recovery: Option<Copy>,
    /// Where the program stands.
    halted: SharedRow,
    /// The line whose margin the pointer is over.
    hovered: SharedRow,
    pub committed: Option<Committed>,
    changes: SharedChanges,
    /// Compares with the last commit.
    pub comparing: Option<Task<()>>,
    /// Sends the text to clangd, or saves it, after a pause in typing.
    pub after_typing: Option<Task<()>>,
    /// The parameters of suggested functions, which Tab goes through.
    calls: SharedCalls,
    /// The problem that may be shown, because the pointer rests on it.
    problem: Option<Rc<DiagnosticEntry>>,
    resting: Option<Task<()>>,
}

fn scroll_to(editor: &mut EditorState, row: usize, cx: &mut Context<EditorState>) {
    let shown = editor.visible_row_range();
    let is_shown = |rows: &Range<usize>| rows.start < row && row + 1 < rows.end;
    if let (Some(height), false) = (editor.line_height(), shown.as_ref().is_some_and(is_shown)) {
        // A small editor has fewer lines than usually stay above.
        let above = shown.map_or(LINES_ABOVE, |rows| rows.len() / 3);
        let top = row.saturating_sub(above.min(LINES_ABOVE));
        editor.set_scroll_offset(point(px(0.), -height * top as f32), cx);
    }
}

impl Document {
    pub fn new(
        path: PathBuf,
        text: String,
        breakpoints: Entity<Breakpoints>,
        assistant: Entity<Assistant>,
        show_document: ShowDocumentHandler,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let text: SharedString = text.into();
        let language = files::language(&path);
        let path: SharedPath = Rc::new(RefCell::new(path));
        let (halted, hovered) = (SharedRow::default(), SharedRow::default());
        let changes = SharedChanges::default();
        let calls = SharedCalls::default();
        let marks = Rc::new(Marks {
            path: path.clone(),
            breakpoints,
            halted: halted.clone(),
            hovered: hovered.clone(),
            changes: changes.clone(),
        });
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .indent_guides(false)
                .searchable(true)
                .smart_indent(true)
                .cursor_surrounding_lines(Some(6))
                .default_value(text.clone());
            editor.create_line_decorations_collection(marks, cx);
            assistant::install(
                &mut editor,
                path.clone(),
                calls.clone(),
                assistant,
                show_document,
            );
            editor
        });
        let document = Self {
            path,
            editor,
            saved_text: text,
            modified: false,
            read_only: None,
            recovery: None,
            halted,
            hovered,
            committed: None,
            changes,
            comparing: None,
            after_typing: None,
            calls,
            problem: None,
            resting: None,
        };
        document.apply_settings(window, cx);
        document
    }

    /// Each open editor owns only its own copy, even across windows.
    pub fn snapshot(&mut self, folder: &Path, cx: &App) -> std::io::Result<()> {
        if !self.modified {
            self.discard_snapshot();
            return Ok(());
        }
        let text = self.editor.read(cx).value();
        if let Some(copy) = &self.recovery {
            return copy.write(&text);
        }
        self.recovery = Some(Copy::new(folder, &self.path(), &self.saved_text, &text)?);
        Ok(())
    }

    pub fn discard_snapshot(&mut self) {
        if let Some(copy) = self.recovery.take() {
            copy.discard();
        }
    }

    pub fn path(&self) -> PathBuf {
        self.path.borrow().clone()
    }

    pub fn is(&self, path: &Path) -> bool {
        *self.path.borrow() == path
    }

    pub fn name(&self) -> SharedString {
        file_name(&self.path.borrow())
    }

    pub fn rename(&self, path: PathBuf, cx: &mut App) {
        let language = files::language(&path);
        self.path.replace(path);
        self.editor
            .update(cx, |editor, cx| editor.set_highlighter(language, cx));
    }

    pub fn apply_settings(&self, window: &mut Window, cx: &mut App) {
        let settings = preferences::get(cx).editor.clone();
        let tab = files::indentation(&self.saved_text, settings.tab_width as usize);
        self.editor.update(cx, |editor, cx| {
            editor.set_tab_size(tab, cx);
            editor.set_soft_wrap(settings.wrap_lines, window, cx);
            editor.set_auto_close(settings.close_brackets, window, cx);
        });
    }

    /// Shows a text that changed on disk, at the same place.
    pub fn reload(&mut self, text: String, window: &mut Window, cx: &mut App) {
        let text: SharedString = text.into();
        self.saved_text = text.clone();
        self.modified = false;
        self.editor.update(cx, |editor, cx| {
            let (position, scroll) = (editor.cursor_position(), editor.scroll_offset());
            editor.set_value(text, window, cx);
            editor.set_cursor_position(position, window, cx);
            editor.set_scroll_offset(scroll, cx);
        });
    }

    pub fn show_problems<'a>(&self, problems: impl Iterator<Item = &'a Diagnostic>, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
            let text = editor.text().clone();
            if let Some(shown) = editor.diagnostics_mut() {
                shown.reset(&text);
                shown.extend(problems.cloned());
            }
            cx.notify();
        });
    }

    /// The editor shows a problem as soon as the pointer touches it. This hides
    /// it again, and returns it so that it can wait until the pointer rests.
    pub fn hold_back_problem(&mut self, cx: &mut App) -> Option<Rc<DiagnosticEntry>> {
        let problem = self.editor.read(cx).diagnostic_popover()?;
        if self
            .problem
            .as_ref()
            .is_some_and(|own| Rc::ptr_eq(own, &problem))
        {
            return None;
        }
        self.hide_problem(cx);
        Some(problem)
    }

    pub fn wait_with_problem(&mut self, waiting: Task<()>) {
        self.resting = Some(waiting);
    }

    /// Shows it if the pointer is still there.
    pub fn show_problem(&mut self, problem: &DiagnosticEntry, window: &Window, cx: &mut App) {
        let position = window.mouse_position();
        self.problem = self.editor.update(cx, |editor, cx| {
            let InputHitArea::Text { offset, .. } = editor.hit_test(position)?.area else {
                return None;
            };
            if editor.diagnostics()?.for_offset(offset) != Some(problem) {
                return None;
            }
            editor.present_diagnostic(problem.clone(), cx);
            editor.diagnostic_popover()
        });
    }

    /// Nobody who types or clicks wants to read it now.
    pub fn hide_problem(&mut self, cx: &mut App) {
        self.problem = None;
        self.resting = None;
        self.editor
            .update(cx, |editor, cx| editor.clear_diagnostic_popover(cx));
    }

    /// Selects the first parameter of a function that a suggestion has written.
    pub fn select_first_parameter(&self, cx: &mut App) {
        self.select_in_line(cx, |line, column| {
            self.calls.borrow_mut().written(line, column)
        });
    }

    /// Selects the next one, or goes behind the call. `false` if the cursor is
    /// in no function that was suggested.
    pub fn next_parameter(&self, cx: &mut App) -> bool {
        self.select_in_line(cx, |line, column| {
            self.calls.borrow_mut().next(line, column)
        })
    }

    fn select_in_line(
        &self,
        cx: &mut App,
        choose: impl FnOnce(&str, usize) -> Option<Range<usize>>,
    ) -> bool {
        self.editor.update(cx, |editor, cx| {
            if editor.selections().len() != 1 {
                return false;
            }
            let text = editor.text();
            let cursor = editor.selected_range().end;
            let row = text.offset_to_position(cursor).line;
            let start = text.position_to_offset(&Position::new(row, 0));
            let line = text.slice(start..text.len()).chars();
            let line: String = line.take_while(|c| *c != '\n').collect();
            let Some(range) = choose(&line, cursor - start) else {
                return false;
            };
            editor.set_selected_range(start + range.start..start + range.end, cx);
            true
        })
    }

    pub fn set_halted(&self, row: Option<usize>, cx: &mut App) {
        if self.halted.replace(row) != row {
            self.repaint(cx);
        }
    }

    /// Marks the lines that differ from the last commit.
    pub fn set_changes(&self, changes: Vec<Hunk>, cx: &mut App) {
        if *self.changes.borrow() != changes {
            self.changes.replace(changes);
            self.repaint(cx);
        }
    }

    #[cfg(test)]
    pub fn changes(&self) -> Vec<Hunk> {
        self.changes.borrow().clone()
    }

    /// Changes only what differs, so that breakpoints keep their lines and one
    /// undo brings the old text back.
    pub fn replace(&self, text: &str, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
            let old = editor.value();
            let (start, old_end, new_end) = difference(&old, text);
            let rope = editor.text();
            let range = lsp_types::Range {
                start: rope.offset_to_position(start),
                end: rope.offset_to_position(old_end),
            };
            let new_text = text[start..new_end].to_owned();
            editor.apply_lsp_edits(&vec![lsp_types::TextEdit { range, new_text }], window, cx);
        });
    }

    /// Changes the selected lines, or the one with the cursor.
    pub fn edit_lines(&self, command: LineCommand, window: &mut Window, cx: &mut App) {
        let comment = line_edits::comment_of(&self.path.borrow());
        self.editor.update(cx, |editor, cx| {
            let text = editor.value();
            let edit = line_edits::edit(&text, editor.selected_range(), command, comment);
            let Some(edit) = edit else { return };
            let rope = editor.text();
            let range = lsp_types::Range {
                start: rope.offset_to_position(edit.range.start),
                end: rope.offset_to_position(edit.range.end),
            };
            let new_text = edit.text;
            editor.apply_lsp_edits(&vec![lsp_types::TextEdit { range, new_text }], window, cx);
            editor.set_selected_range(edit.selection, cx);
        });
    }

    #[cfg(test)]
    pub fn halted(&self) -> Option<usize> {
        self.halted.get()
    }

    pub fn repaint(&self, cx: &mut App) {
        self.editor.update(cx, |_, cx| cx.notify());
    }

    /// Puts the cursor at `start`, with `length` characters selected.
    pub fn show(&self, start: Position, length: u32, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
            editor.unfold_at(start, cx);
            editor.set_cursor_position(start, window, cx);
            if length > 0 {
                let end = Position::new(start.line, start.character + length);
                let text = editor.text();
                let range = text.position_to_offset(&start)..text.position_to_offset(&end);
                editor.set_selected_range(range, cx);
            }
            scroll_to(editor, start.line as usize, cx);
        });
    }

    /// Scrolls only if the line is outside of what was drawn last.
    pub fn bring_into_view(&self, row: usize, cx: &mut App) {
        self.editor
            .update(cx, |editor, cx| scroll_to(editor, row, cx));
    }

    /// Folds the block around the cursor, or unfolds it.
    pub fn toggle_fold(&self, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
            let line = editor.cursor_position().line as usize;
            let blocks = editor.fold_candidates().iter();
            let around = blocks.filter(|block| (block.start_line..=block.end_line).contains(&line));
            let Some(start) = around.map(|block| block.start_line).max() else {
                return;
            };
            let inside = Position::new(start as u32 + 1, 0);
            if !editor.unfold_at(inside, cx) {
                editor.set_cursor_position(Position::new(start as u32, 0), window, cx);
                editor.set_folded(start, true, cx);
            }
        });
    }

    /// Leaves only the first and last lines of the outermost blocks, or shows
    /// everything again.
    pub fn fold_all(&self, folded: bool, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
            if !folded {
                editor.unfold_all(cx);
                return;
            }
            let line = editor.cursor_position().line as usize;
            let mut blocks = editor.fold_candidates().iter();
            // The cursor would be on a hidden line.
            let around =
                blocks.find(|block| (block.start_line + 1..block.end_line).contains(&line));
            if let Some(start) = around.map(|block| block.start_line) {
                editor.set_cursor_position(Position::new(start as u32, 0), window, cx);
            }
            editor.fold_all(cx);
        });
    }

    /// The line whose margin is at this place of the window.
    pub fn margin_row(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        use gpui_kit::component::input::GutterColumn;
        let hit = self.editor.read(cx).hit_test(position)?;
        match hit.area {
            // The arrows of foldable blocks keep their own click.
            InputHitArea::Gutter {
                column: Some(GutterColumn::FoldIcons),
                ..
            } => None,
            InputHitArea::Gutter { .. } => hit.row,
            _ => None,
        }
    }

    pub fn set_hovered(&self, row: Option<usize>, cx: &mut App) {
        if self.hovered.replace(row) != row {
            self.repaint(cx);
        }
    }
}

struct Marks {
    path: SharedPath,
    breakpoints: Entity<Breakpoints>,
    halted: SharedRow,
    hovered: SharedRow,
    changes: SharedChanges,
}

/// The part that differs: where it begins, and its ends in both texts.
fn difference(old: &str, new: &str) -> (usize, usize, usize) {
    let same = |(a, b): &(char, char)| a == b;
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let ends = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end: usize = ends.take_while(same).map(|(c, _)| c.len_utf8()).sum();
    (start, old.len() - end, new.len() - end)
}

impl Marks {
    /// A bar beside the lines that differ from the last commit. The icon of a
    /// breakpoint is more important and has the same place.
    fn mark_changes(&self, rows: &Range<usize>, result: &mut Vec<LineDecoration>, cx: &App) {
        let theme = cx.theme();
        let taken: Vec<usize> = result.iter().map(LineDecoration::row).collect();
        for hunk in self.changes.borrow().iter() {
            let (icon, color, lines) = if hunk.new.is_empty() {
                // At the line before the gap, except at the top of the file.
                let row = hunk.new.start.saturating_sub(1);
                (assets::CHANGE_REMOVED, theme.red, row..row + 1)
            } else if hunk.old.is_empty() {
                (assets::CHANGE_BAR, theme.green, hunk.new.clone())
            } else {
                (assets::CHANGE_BAR, theme.blue, hunk.new.clone())
            };
            let visible = lines.start.max(rows.start)..lines.end.min(rows.end);
            for row in visible.filter(|row| !taken.contains(row)) {
                result.push(LineDecoration::new(row).with_gutter_icon(icon, color));
            }
        }
    }
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let theme = cx.theme();
        let path = self.path.borrow();
        let mut result = Vec::new();
        let mut halted_icon = "icons/arrow-right.svg";
        let mut hovered = self.hovered.get().filter(|row| rows.contains(row));
        let breakpoints = self.breakpoints.read(cx);
        for (row, enabled) in breakpoints.in_file(&path) {
            if hovered == Some(row) {
                hovered = None;
            }
            if !rows.contains(&row) {
                continue;
            }
            if self.halted.get() == Some(row) {
                halted_icon = assets::BREAKPOINT_HALTED;
                continue;
            }
            let (icon, color) = match breakpoints.state(&path, row) {
                _ if !enabled => (assets::BREAKPOINT_OFF, theme.danger),
                // The program never stops here.
                Some(BreakpointState::NoCode | BreakpointState::NoSlot { .. }) => {
                    (assets::BREAKPOINT_OFF, theme.muted_foreground)
                }
                Some(BreakpointState::Wrong { .. }) => {
                    (assets::BREAKPOINT_OFF, theme.muted_foreground)
                }
                _ => {
                    let icon = match breakpoints.rule(&path, row) {
                        Some(rule) if !rule.message.is_empty() => assets::BREAKPOINT_MESSAGE,
                        Some(rule) if !rule.is_empty() => assets::BREAKPOINT_RULE,
                        _ => assets::BREAKPOINT,
                    };
                    (icon, theme.danger)
                }
            };
            result.push(LineDecoration::new(row).with_gutter_icon(icon, color));
        }
        if let Some(row) = hovered {
            let color = theme.danger.opacity(0.35);
            result.push(LineDecoration::new(row).with_gutter_icon(assets::BREAKPOINT, color));
        }
        if let Some(row) = self.halted.get().filter(|row| rows.contains(row)) {
            result.push(
                LineDecoration::new(row)
                    .with_background(theme.warning.opacity(0.16))
                    .with_gutter_icon(halted_icon, theme.warning),
            );
        }
        self.mark_changes(&rows, &mut result, cx);
        result
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn only_the_different_part_is_replaced() {
        for (old, new, expected) in [
            ("abc", "abc", (3, 3, 3)),
            ("a\nb\nc\n", "a\nX\nc\n", (2, 3, 3)),
            ("aa", "aaa", (2, 2, 3)),
            ("è\n", "é\n", (0, 2, 2)),
            ("", "x", (0, 0, 1)),
        ] {
            assert_eq!(difference(old, new), expected, "{old:?} {new:?}");
            let (start, old_end, new_end) = expected;
            assert_eq!(
                [&old[..start], &new[start..new_end], &old[old_end..]].concat(),
                new
            );
        }
    }
}
