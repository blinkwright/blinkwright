//! A separate read-only view keeps binary data away from text saves and recovery.
use gpui_kit::{
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        h_flex,
        input::{Input, InputState},
        notification::Notification,
        v_flex,
    },
    *,
};
use project::bytes::{self, PAGE, Page};
use std::path::PathBuf;

struct Viewer {
    path: PathBuf,
    page: Page,
    jump: Entity<InputState>,
}

pub fn open(path: PathBuf, window: &mut Window, cx: &mut App) {
    let page = match bytes::read(&path, 0) {
        Ok(page) => page,
        Err(message) => {
            window.push_notification(Notification::error(message), cx);
            return;
        }
    };
    let jump = cx.new(|cx| InputState::new(window, cx).placeholder("0x100"));
    let name = crate::palette::file_name(&path);
    let view = cx.new(|_| Viewer { path, page, jump });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(name.clone()).w(px(750.)).child(view.clone())
    });
}

impl Viewer {
    fn go(&mut self, offset: Result<u64, String>, window: &mut Window, cx: &mut Context<Self>) {
        match offset.and_then(|n| bytes::read(&self.path, n)) {
            Ok(page) => {
                self.page = page;
                cx.notify();
            }
            Err(message) => {
                window.push_notification(Notification::error(message), cx);
            }
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = self.page.offset;
        let size = self.page.size;
        let end = start + self.page.data.len() as u64;
        let label = if size == 0 {
            "Empty file".into()
        } else {
            format!("0x{start:X} – 0x{:X} of {size} bytes", end - 1)
        };
        v_flex()
            .gap_3()
            .child(format!("Read only · {label}"))
            .child(
                v_flex()
                    .id("file-bytes")
                    .font_family(crate::debug::mono(cx))
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .h(px(332.))
                    .overflow_scroll()
                    .child("Offset    00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F  ASCII")
                    .children(
                        self.page
                            .lines()
                            .into_iter()
                            .map(|line| div().whitespace_nowrap().child(line)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("previous")
                            .label("Previous")
                            .disabled(start == 0)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go(Ok(start.saturating_sub(PAGE)), window, cx)
                            })),
                    )
                    .child(
                        Button::new("next")
                            .label("Next")
                            .disabled(end >= size)
                            .on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.go(Ok(end), window, cx)
                                }),
                            ),
                    )
                    .child(Button::new("refresh").label("Refresh").on_click(
                        cx.listener(move |this, _, window, cx| this.go(Ok(start), window, cx)),
                    ))
                    .child(div().flex_1().child(Input::new(&self.jump)))
                    .child(
                        Button::new("go")
                            .label("Go to offset")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let offset = bytes::offset(&this.jump.read(cx).value());
                                this.go(offset, window, cx);
                            })),
                    ),
            )
    }
}
