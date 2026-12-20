//! Render a snapshot of the editor. Edits to memory regions stay in its undo history.
use crate::{
    dialogs::{self, Field},
    document::Document,
    files,
};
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
use std::rc::Rc;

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
    pub fn apply(
        &self,
        region: &str,
        origin: &str,
        length: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        if self.editor.read(cx).value() != self.text
            || !files::read(&self.path).is_ok_and(|text| text.as_str() == self.saved.as_ref())
        {
            return Err("The script changed. Reopen Memory regions and review it again.".into());
        }
        let draft = preview::linker_draft(&self.path, &self.text, region, origin, length)?;
        self.editor
            .update(cx, |field, cx| field.replace_all(draft, window, cx));
        Ok(())
    }

    fn edit(&self, region: &linker::Region, window: &mut Window, cx: &mut App) {
        let snapshot = self.clone();
        let name = region.name.clone();
        let fields = vec![
            Field::new(
                "Origin",
                "Start address, aligned to four bytes",
                &format!("{:#010X}", region.origin),
            ),
            Field::new(
                "Length",
                "Use bytes, 128K or 1M",
                &region.length.to_string(),
            ),
        ];
        window.close_dialog(cx);
        window.defer(cx, move |window, cx| {
            dialogs::ask_values(
                "Edit memory region",
                "Apply to editor",
                fields,
                move |values, window, cx| snapshot.apply(&name, &values[0], &values[1], window, cx),
                window,
                cx,
            );
        });
    }

    fn row(&self, i: usize, block: &Block, cx: &App) -> AnyElement {
        let text = block.label();
        match block {
            Block::Heading { depth, .. } => div()
                .pt_2()
                .text_size(px(25. - f32::from(*depth) * 2.))
                .child(text)
                .into_any_element(),
            Block::Text { .. } => div().text_sm().child(text).into_any_element(),
            Block::Code { .. } | Block::Segment { .. } => div()
                .text_xs()
                .bg(cx.theme().sidebar)
                .p_2()
                .rounded_md()
                .font_family(crate::debug::mono(cx))
                .child(text)
                .into_any_element(),
            Block::Region(r) => {
                let snapshot = self.clone();
                let region = r.clone();
                h_flex()
                    .gap_3()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(crate::debug::mono(cx))
                                    .child(text.lines().next().unwrap_or_default().to_owned()),
                            )
                            .children(r.bank.as_ref().filter(|_| r.check().is_ok()).map(|bank| {
                                let part = |n: u64| relative(n as f32 / bank.length as f32);
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(6.))
                                    .bg(cx.theme().sidebar)
                                    .child(
                                        div()
                                            .absolute()
                                            .h_full()
                                            .left(part(r.origin - bank.origin))
                                            .w(part(r.length))
                                            .bg(cx.theme().success),
                                    )
                            }))
                            .child(crate::preferences::controls::muted(
                                r.check().err().unwrap_or_else(|| r.limits()),
                                cx,
                            )),
                    )
                    .child(
                        Button::new(("region", i))
                            .small()
                            .label("Edit…")
                            .on_click(move |_, window, cx| snapshot.edit(&region, window, cx)),
                    )
                    .into_any_element()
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
    window.open_dialog(cx,move|dialog,window,cx|{
        let mut body=v_flex().id("preview").gap_3()
            .max_h(window.viewport_size().height-px(205.)).overflow_y_scroll();
        if matches!(rows.first(),Some(Block::Region(_))){
            let hint="Bars show the assigned range in each known bank. Check usage in the build log. Editor auto-save applies.";
            body=body.child(crate::preferences::controls::muted(hint,cx));
        }
        if rows.is_empty(){body=body.child("No content to display.");}
        for (i,block) in rows.iter().enumerate(){body=body.child(snapshot.row(i,block,cx));}
        dialog.title(title).centered().w(px(790.)).child(body)
    });
}
