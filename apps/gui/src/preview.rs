//! Render a snapshot of the editor. Edits to memory regions stay in its undo history.
use crate::{
    debug::{Session, size_text},
    document::Document,
    files,
};
use api::{GetHeap, Heap, StackUse};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::Button,
        h_flex,
        input::{EditorState, Input, InputEvent, InputState, Position},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{
    linker,
    preview::{self, Block},
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};
const LINES_ABOVE: usize = 6;

/// How much of the stack and the heap the chip has in use.
type Measured = RefCell<Vec<String>>;
type Comparison = RefCell<Option<Rc<Vec<Block>>>>;
pub(crate) mod compiler;
pub(crate) mod memory;

#[derive(Clone)]
pub(crate) struct Snapshot {
    editor: Entity<EditorState>,
    path: std::path::PathBuf,
    text: SharedString,
    saved: SharedString,
}

impl Snapshot {
    pub fn new(document: &Document, cx: &App) -> Self {
        Self {
            editor: document.editor.clone(),
            text: document.editor.read(cx).value(),
            path: document.path(),
            saved: document.saved_text.clone(),
        }
    }
    pub(crate) fn replace(
        &mut self,
        draft: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        self.check_current(cx)?;
        self.editor
            .update(cx, |field, cx| field.replace_all(draft, window, cx));
        self.text = self.editor.read(cx).value();
        Ok(())
    }

    fn check_current(&self, cx: &App) -> Result<(), String> {
        if self.editor.read(cx).value() != self.text
            || !files::read(&self.path).is_ok_and(|text| {
                text.as_str() == self.saved.as_ref() || text.as_str() == self.text.as_ref()
            })
        {
            return Err("The file changed. Reopen the preview and review it again.".into());
        }
        Ok(())
    }

    fn compare_map(&self, comparison: Weak<Comparison>, window: &mut Window, cx: &mut App) {
        let snapshot = self.clone();
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Compare with newer map".into()),
        });
        let executor = cx.background_executor().clone();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(mut paths))) = answer.await else {
                    return;
                };
                let Some(after) = paths.pop() else { return };
                let before = snapshot.path.clone();
                let text = snapshot.text.clone();
                let names = format!("Before: {}\nAfter: {}", before.display(), after.display());
                let result = executor
                    .spawn(async move { preview::compare_maps(&before, &text, &after) })
                    .await;
                cx.update(|window, cx| {
                    let Some(page) = comparison.upgrade() else {
                        return;
                    };
                    if snapshot.editor.read(cx).value() != snapshot.text
                        || !window.has_active_dialog(cx)
                    {
                        return;
                    }
                    match result {
                        Ok(mut rows) => {
                            if rows.is_empty() {
                                rows.push(Block::Text {
                                    text: "No output section or memory region changes.".into(),
                                });
                            }
                            rows.insert(0, Block::Text { text: names });
                            page.replace(Some(Rc::new(rows)));
                            window.refresh();
                        }
                        Err(message) => window.push_notification(Notification::error(message), cx),
                    }
                })
                .ok();
            })
            .detach();
    }

    /// Closes the preview and shows a line of the source, counted from 1.
    fn jump(&self) -> impl Fn(usize, &mut Window, &mut App) + 'static {
        let (editor, height) = (self.editor.clone(), LINES_ABOVE);
        move |line, window, cx| {
            let row = line.saturating_sub(1);
            window.close_dialog(cx);
            editor.update(cx, |editor, cx| {
                editor.set_cursor_position(Position::new(row as u32, 0), window, cx);
                if let Some(line) = editor.line_height() {
                    let top = row.saturating_sub(height);
                    editor.set_scroll_offset(point(px(0.), -line * top as f32), cx);
                }
                editor.focus(window, cx);
            });
        }
    }

    /// The way from an address to its record.
    fn address_line(&self, address: &Entity<InputState>, cx: &App) -> impl IntoElement + use<> {
        let (snapshot, input) = (self.clone(), address.clone());
        h_flex()
            // Room for the frame of the field.
            .p_1()
            .gap_2()
            .child(crate::preferences::controls::muted("Go to address", cx))
            .child(div().w(px(180.)).child(Input::new(address).small()))
            .child(
                Button::new("go-to-address")
                    .small()
                    .label("Show record")
                    .on_click(move |_, window, cx| snapshot.show_address(&input, window, cx)),
            )
    }

    pub(crate) fn show_address(
        &self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let address = project::bytes::offset(&input.read(cx).value());
        match address.and_then(|address| project::hex::find(&self.text, address)) {
            Ok(record) => self.jump()(record.line, window, cx),
            Err(why) => window.push_notification(Notification::error(why), cx),
        }
    }

    fn row(&self, block: &Block, cx: &App) -> AnyElement {
        let text = block.label();
        match block {
            Block::Heading { depth, .. } => div()
                .pt_2()
                .text_size(px(25. - f32::from(*depth) * 2.))
                .child(text)
                .into_any_element(),
            Block::Text { .. } => div().text_sm().child(text).into_any_element(),
            Block::Bank(_) | Block::MapRegion(_) => {
                let (used, total) = match block {
                    Block::Bank(s) => (s.assigned, s.bank.length),
                    Block::MapRegion(s) => (s.run_bytes, s.region.length),
                    _ => unreachable!(),
                };
                let part = relative(used as f32 / total.max(1) as f32);
                v_flex()
                    .gap_1()
                    .pt_2()
                    .child(
                        div()
                            .text_sm()
                            .child(text.lines().next().unwrap_or_default().to_owned()),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w_full()
                            .bg(cx.theme().sidebar)
                            .child(div().h_full().w(part).bg(cx.theme().success)),
                    )
                    .children(
                        text.lines()
                            .skip(1)
                            .map(|line| crate::preferences::controls::muted(line.to_owned(), cx)),
                    )
                    .into_any_element()
            }
            Block::Code { .. }
            | Block::MapSection(_)
            | Block::MapRegionChange(_)
            | Block::MapSectionChange(_) => div()
                .text_xs()
                .bg(cx.theme().sidebar)
                .p_2()
                .rounded_md()
                .font_family(crate::debug::mono(cx))
                .child(text)
                .into_any_element(),
            Block::Segment { line, .. } | Block::Damaged { line, .. } => {
                let is_damaged = matches!(block, Block::Damaged { .. });
                let hover = cx.theme().sidebar_accent;
                let (jump, line) = (self.jump(), *line);
                div()
                    .id(("record", line))
                    .debug_selector(move || format!("record-{line}"))
                    .cursor_pointer()
                    .text_xs()
                    .bg(cx.theme().sidebar)
                    .hover(move |row| row.bg(hover))
                    .when(is_damaged, |row| row.text_color(cx.theme().danger))
                    .p_2()
                    .rounded_md()
                    .font_family(crate::debug::mono(cx))
                    .child(text)
                    .on_click(move |_, window, cx| jump(line, window, cx))
                    .into_any_element()
            }
            Block::Compiler(_) | Block::Region(_) | Block::Placement(_) => {
                unreachable!("Memory view handles script rows")
            }
        }
    }
}

pub fn show(
    document: &Document,
    window: &mut Window,
    cx: &mut Context<crate::workbench::Workbench>,
) {
    let snapshot = Snapshot::new(document, cx);
    let workbench = cx.weak_entity();
    let Some(title) = preview::title(&snapshot.path) else {
        return;
    };
    let text = snapshot.text.clone();
    let path = snapshot.path.clone();
    let result = cx
        .background_executor()
        .spawn(async move { preview::blocks(&path, &text) });
    window
        .spawn(cx, async move |cx| {
            let result = result.await;
            cx.update(|window, cx| {
                let Some(view) = workbench.upgrade() else {
                    return;
                };
                let view = view.read(cx);
                let session = view.session.clone();
                let current = view.documents.get(view.active);
                if !current
                    .is_some_and(|doc| doc.editor == snapshot.editor && doc.is(&snapshot.path))
                    || snapshot.editor.read(cx).value() != snapshot.text
                    || window.has_active_dialog(cx)
                {
                    return;
                }
                match result {
                    Ok(rows) if matches!(rows.first(), Some(Block::Region(_))) => {
                        memory::open(snapshot, rows, window, cx);
                    }
                    Ok(rows) if matches!(rows.first(), Some(Block::Compiler(_))) => {
                        if let Some(Block::Compiler(options)) = rows.into_iter().next() {
                            compiler::open(snapshot, options, window, cx);
                        }
                    }
                    Ok(rows) => {
                        let measured = Rc::new(Measured::default());
                        if is_map(&rows) {
                            measure(&session, &measured, window, cx);
                        }
                        open_rows(snapshot, title, Rc::new(rows), measured, window, cx);
                    }
                    Err(message) => {
                        window.push_notification(Notification::error(message), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
}

fn is_map(rows: &[Block]) -> bool {
    matches!(
        rows.first(),
        Some(Block::MapRegion(_) | Block::MapSection(_))
    )
}

/// Asks the chip only if it is stopped anyway. The answer can come after the
/// dialog has opened.
fn measure(session: &Entity<Session>, measured: &Rc<Measured>, window: &mut Window, cx: &mut App) {
    if !session.read(cx).state().is_halted() {
        return;
    }
    let (measured, handle) = (measured.clone(), window.window_handle());
    session.update(cx, |session, cx| {
        session.ask(
            GetHeap {},
            move |session, heaps, cx| {
                let stack = session.stack_use.as_ref().and_then(stack_line);
                let heaps = heaps.map(|found| found.heaps).unwrap_or_default();
                *measured.borrow_mut() = stack
                    .into_iter()
                    .chain(heaps.iter().map(heap_line))
                    .collect();
                cx.defer(move |cx| {
                    handle.update(cx, |_, window, _| window.refresh()).ok();
                });
            },
            cx,
        );
    });
}

fn stack_line(stack: &StackUse) -> Option<String> {
    let size = size_text(stack.top.saturating_sub(stack.limit));
    let whose = stack.thread.as_ref().map(|name| format!(" of {name}"));
    let most = match stack.highest {
        Some(highest) => format!("{} at most", size_text(highest)),
        None => "choose Measure in the debug panel for the highest use".into(),
    };
    Some(format!(
        "Stack{} · {} of {size} · {most}",
        whose.unwrap_or_default(),
        size_text(stack.used?),
    ))
}

fn heap_line(heap: &Heap) -> String {
    let (used, size) = (size_text(heap.used), size_text(heap.size));
    let most = heap.lowest_free.map(|free| {
        let most = heap.size.saturating_sub(free);
        format!(" · {} at most", size_text(most))
    });
    format!(
        "Heap {} · {used} of {size}{}",
        heap.name,
        most.unwrap_or_default()
    )
}

fn open_rows(
    snapshot: Snapshot,
    title: &'static str,
    rows: Rc<Vec<Block>>,
    measured: Rc<Measured>,
    window: &mut Window,
    cx: &mut App,
) {
    let comparison = Rc::new(Comparison::default());
    let is_hex = matches!(rows.first(), Some(Block::Segment { .. }));
    let address = cx.new(|cx| InputState::new(window, cx).placeholder("0x08004000"));
    let base = snapshot.clone();
    window
        .subscribe(&address, cx, move |input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                base.show_address(&input, window, cx);
            }
        })
        .detach();
    window.open_dialog(cx, move |dialog, window, cx| {
        let back = comparison.clone();
        let dialog = dialog.on_cancel(move |_, window, _| {
            let close = back.take().is_none();
            window.refresh();
            close
        });
        let comparing = comparison.borrow().is_some();
        let rows = comparison.borrow().clone().unwrap_or_else(|| rows.clone());
        let mut body = v_flex()
            .id("preview")
            .gap_3()
            .max_h(window.viewport_size().height - px(205.))
            .overflow_y_scroll();
        if is_map(&rows) {
            let base = snapshot.clone();
            let target = Rc::downgrade(&comparison);
            body = body.child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(crate::preferences::controls::muted(
                        "Execution addresses only. Heap and stack sizes are static reservations.",
                        cx,
                    ))
                    .child(
                        Button::new("compare-map")
                            .small()
                            .label("Compare with…")
                            .on_click(move |_, window, cx| {
                                base.compare_map(target.clone(), window, cx)
                            }),
                    ),
            );
            let lines = measured.borrow();
            if !lines.is_empty() {
                let title = "In use while the program is stopped";
                body = body.child(
                    v_flex()
                        .debug_selector(|| "measured".into())
                        .flex_none()
                        .gap_1()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(crate::preferences::controls::muted(title, cx))
                        .children(lines.iter().map(|line| div().text_sm().child(line.clone()))),
                );
            }
        }
        if is_hex {
            body = body.child(snapshot.address_line(&address, cx));
        }
        if rows.is_empty() {
            body = body.child("No content to display.");
        }
        for block in rows.iter() {
            body = body.child(div().flex_none().child(snapshot.row(block, cx)));
        }
        let title = if comparing {
            let back = comparison.clone();
            let top = Button::new("back-to-map")
                .label("← Back to linker map")
                .on_click(move |_, window, _| {
                    back.take();
                    window.refresh();
                });
            body = v_flex().id("map-comparison").gap_3().child(top).child(body);
            "Linker map comparison"
        } else {
            title
        };
        dialog.title(title).centered().w(px(790.)).child(body)
    });
}
