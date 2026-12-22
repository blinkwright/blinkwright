//! Render a snapshot of the editor. Edits to memory regions stay in its undo history.
use crate::{document::Document, files};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _, button::Button, h_flex, input::EditorState,
        notification::Notification, v_flex,
    },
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
            | Block::Segment { .. }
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
                    Ok(rows) => open_rows(snapshot, title, Rc::new(rows), window, cx),
                    Err(message) => {
                        window.push_notification(Notification::error(message), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
}

fn open_rows(
    snapshot: Snapshot,
    title: &'static str,
    rows: Rc<Vec<Block>>,
    window: &mut Window,
    cx: &mut App,
) {
    let comparison = Rc::new(Comparison::default());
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
        if matches!(
            rows.first(),
            Some(Block::MapRegion(_) | Block::MapSection(_))
        ) {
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
