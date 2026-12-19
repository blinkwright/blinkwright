//! An open file: its editor and the marks beside the lines.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use api::BreakpointState;
use gpui_kit::{
    component::{
        ActiveTheme as _,
        input::{
            EditorState, InputHitArea, LineDecoration, LineDecorationProvider, Position,
            RopeExt as _, ShowDocumentHandler,
        },
    },
    *,
};
use language::lsp_types::Diagnostic;

use crate::{
    assets,
    assistant::{self, Assistant, SharedPath},
    breakpoints::Breakpoints,
    files,
    palette::file_name,
    preferences,
};

/// Lines of context shown above a line that is brought into view.
const LINES_ABOVE: usize = 10;

type SharedRow = Rc<Cell<Option<usize>>>;

pub struct Document {
    path: SharedPath,
    pub editor: Entity<EditorState>,
    pub saved_text: SharedString,
    pub modified: bool,
    pub recovery: Option<PathBuf>,
    /// Where the program stands.
    halted: SharedRow,
    /// The line whose margin the pointer is over.
    hovered: SharedRow,
    /// Sends the text to clangd, or saves it, after a pause in typing.
    pub after_typing: Option<Task<()>>,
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
        let marks = Rc::new(Marks {
            path: path.clone(),
            breakpoints,
            halted: halted.clone(),
            hovered: hovered.clone(),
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
            assistant::install(&mut editor, path.clone(), assistant, show_document);
            editor
        });
        let document = Self {
            path,
            editor,
            saved_text: text,
            modified: false,
            recovery: None,
            halted,
            hovered,
            after_typing: None,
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
        if let Some(path) = &self.recovery {
            return storage::replace(path, &text);
        }
        std::fs::create_dir_all(folder)?;
        self.recovery = Some(storage::snapshot(folder, &self.name(), &text)?);
        Ok(())
    }

    pub fn discard_snapshot(&mut self) {
        if let Some(path) = self.recovery.take() {
            std::fs::remove_file(path).ok();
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

    pub fn set_halted(&self, row: Option<usize>, cx: &mut App) {
        if self.halted.replace(row) != row {
            self.repaint(cx);
        }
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
            editor.set_cursor_position(start, window, cx);
            if length > 0 {
                let end = Position::new(start.line, start.character + length);
                let text = editor.text();
                let range = text.position_to_offset(&start)..text.position_to_offset(&end);
                editor.set_selected_range(range, cx);
            }
            let row = start.line as usize;
            let visible = editor
                .visible_row_range()
                .is_some_and(|rows| rows.start < row && row + 1 < rows.end);
            if let (Some(height), false) = (editor.line_height(), visible) {
                let top = row.saturating_sub(LINES_ABOVE);
                editor.set_scroll_offset(point(px(0.), -height * top as f32), cx);
            }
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
        result
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}
