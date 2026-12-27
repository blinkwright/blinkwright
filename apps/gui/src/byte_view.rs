//! A separate read-only view keeps binary data away from text saves and recovery.
use crate::busy::working;
use crate::pages;
use gpui_kit::{
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        h_flex,
        input::{Input, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::bytes::{self, Comparison, Difference, PAGE, Page};
use std::path::PathBuf;

struct Viewer {
    name: SharedString,
    path: PathBuf,
    page: Page,
    jump: Entity<InputState>,
    pattern: Entity<InputState>,
    next_search: Option<(String, Option<u64>)>,
    searching: bool,
    message: String,
    comparison: Option<Compared>,
}

struct Compared {
    path: PathBuf,
    page: Page,
    differences: Vec<Difference>,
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
    let pattern = cx.new(|cx| InputState::new(window, cx).placeholder("DE AD BE EF"));
    let name = crate::palette::file_name(&path);
    let view = cx.new(|_| Viewer {
        name,
        path,
        page,
        jump,
        pattern,
        next_search: None,
        searching: false,
        message: String::new(),
        comparison: None,
    });
    crate::pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(pages::WIDTH)
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .child(view.clone())
    });
}

impl Viewer {
    fn go(&mut self, offset: Result<u64, String>, window: &mut Window, cx: &mut Context<Self>) {
        let changed = offset.and_then(|n| {
            if let Some(other) = &self.comparison {
                let path = other.path.clone();
                let result = bytes::compare(&self.path, &path, n)?;
                self.set_comparison(path, result);
            } else {
                self.page = bytes::read(&self.path, n)?;
            }
            Ok(())
        });
        match changed {
            Ok(()) => {
                self.next_search = None;
                self.message.clear();
                cx.notify();
            }
            Err(message) => {
                window.push_notification(Notification::error(message), cx);
            }
        }
    }

    fn set_comparison(&mut self, path: PathBuf, result: Comparison) {
        self.page = result.before;
        self.comparison = Some(Compared {
            path,
            page: result.after,
            differences: result.differences,
        });
    }

    fn choose_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Compare".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await
                && let Some(path) = paths.pop()
            {
                this.update_in(cx, |this, window, cx| {
                    match bytes::compare(&this.path, &path, this.page.offset) {
                        Ok(result) => {
                            this.set_comparison(path, result);
                            this.next_search = None;
                            this.message.clear();
                            cx.notify();
                        }
                        Err(message) => window.push_notification(Notification::error(message), cx),
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn end_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.comparison = None;
        let offset = if self.page.offset < self.page.size {
            self.page.offset
        } else {
            self.page.size.saturating_sub(PAGE)
        };
        self.go(Ok(offset), window, cx);
    }

    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.pattern.read(cx).value().trim().to_owned();
        let pattern = match bytes::pattern(&typed) {
            Ok(pattern) => pattern,
            Err(message) => {
                window.push_notification(Notification::error(message), cx);
                return;
            }
        };
        let start = match &self.next_search {
            Some((query, Some(next))) if query == &typed => *next,
            Some((query, None)) if query == &typed => {
                self.message = "End of file. Change the offset or pattern to search again.".into();
                cx.notify();
                return;
            }
            _ => self.page.offset,
        };
        self.searching = true;
        self.message = format!("Searching from {start:#X}");
        cx.notify();
        let path = self.path.clone();
        let task = cx
            .background_executor()
            .spawn(async move { bytes::search(&path, start, &pattern) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.searching = false;
                if this.pattern.read(cx).value().trim() != typed {
                    this.message.clear();
                    cx.notify();
                    return;
                }
                match result {
                    Ok(result) => {
                        this.next_search = Some((typed, result.next_offset));
                        this.message = match result.found {
                            Some(found) => match bytes::read(&this.path, found) {
                                Ok(page) => {
                                    this.page = page;
                                    format!("Found at {found:#X}")
                                }
                                Err(message) => message,
                            },
                            None if result.next_offset.is_some() => {
                                "No match in this range. Find next to continue.".into()
                            }
                            None => "No match through the end of the file.".into(),
                        };
                    }
                    Err(message) => {
                        this.message.clear();
                        window.push_notification(Notification::error(message), cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = self.page.offset;
        let (size, length) =
            self.comparison
                .as_ref()
                .map_or((self.page.size, self.page.data.len()), |other| {
                    (
                        self.page.size.max(other.page.size),
                        self.page.data.len().max(other.page.data.len()),
                    )
                });
        let end = start + length as u64;
        let label = if size == 0 {
            "Empty file".into()
        } else {
            format!("0x{start:X} – 0x{:X} of {size} bytes", end - 1)
        };
        let (header, lines) = if let Some(other) = &self.comparison {
            let lines = if other.differences.is_empty() {
                vec!["No differences in this page.".into()]
            } else {
                other.differences.iter().map(Difference::line).collect()
            };
            ("Offset    Before After", lines)
        } else {
            (
                "Offset    00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F  ASCII",
                self.page.lines(),
            )
        };
        let body = v_flex()
            .gap_3()
            .when_some(self.comparison.as_ref(), |view, other| {
                view.child(format!(
                    "{} bytes before · {} bytes after ({}) · {} differences",
                    self.page.size,
                    other.page.size,
                    crate::palette::file_name(&other.path),
                    other.differences.len()
                ))
            })
            .child(
                v_flex()
                    .id("file-bytes")
                    .font_family(crate::debug::mono(cx))
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .h(px(332.))
                    .overflow_scroll()
                    .child(header)
                    .children(
                        lines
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
                            .disabled(start == 0 || self.searching)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go(Ok(start.saturating_sub(PAGE)), window, cx)
                            })),
                    )
                    .child(
                        Button::new("next")
                            .label("Next")
                            .disabled(end >= size || self.searching)
                            .on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.go(Ok(end), window, cx)
                                }),
                            ),
                    )
                    .child(
                        Button::new("refresh")
                            .label("Refresh")
                            .disabled(self.searching)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go(Ok(start), window, cx)
                            })),
                    )
                    .child(div().flex_1().child(Input::new(&self.jump)))
                    .child(
                        Button::new("go")
                            .label("Go to offset")
                            .disabled(self.searching)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let offset = bytes::offset(&this.jump.read(cx).value());
                                this.go(offset, window, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .when(self.comparison.is_none(), |row| {
                        row.child(div().flex_1().child(Input::new(&self.pattern)))
                            .child(
                                Button::new("find-bytes")
                                    .label("Find next")
                                    .disabled(self.searching)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.find(window, cx)),
                                    ),
                            )
                    })
                    .child(
                        Button::new("compare-bytes")
                            .icon(crate::pages::Act::Choose.icon())
                            .label("Compare with another")
                            .disabled(self.searching)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_comparison(window, cx)
                            })),
                    )
                    .when(self.comparison.is_some(), |row| {
                        row.child(Button::new("end-compare").label("Show bytes").on_click(
                            cx.listener(|this, _, window, cx| this.end_comparison(window, cx)),
                        ))
                    }),
            )
            .when(!self.message.is_empty(), |view| {
                view.child(match self.searching {
                    true => working(self.message.clone()).into_any_element(),
                    false => self.message.clone().into_any_element(),
                })
            });
        pages::Page::new(self.name.clone())
            .hint(format!("Only to look at · {label}"))
            // The bytes and both rows below them, also with a message.
            .most(px(680.))
            .body([body])
            .show(cx)
    }
}
