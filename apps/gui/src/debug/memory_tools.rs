//! Search, fill, save and compare, from the memory view.

use api::{CompareMemory, Comparison, FillMemory, FindMemory, SaveMemory};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        v_flex,
    },
    *,
};

use super::{
    memory::{MemoryView, page_for_match},
    session::ask,
};
use crate::dialogs::{self, Field};

/// How far a search looks. Stop at the first match.
const SEARCHED: u32 = 2 * 1024 * 1024;

/// Bytes as `01 A0`, or a text as `"ready"`.
fn parse_bytes(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if let Some(text) = text.strip_prefix('"') {
        let text = text.strip_suffix('"').unwrap_or(text);
        return (!text.is_empty()).then(|| text.as_bytes().to_vec());
    }
    let digits = text.strip_prefix("0x").unwrap_or(text);
    api::hex::decode(digits).filter(|bytes| !bytes.is_empty())
}

fn parse_length(text: &str) -> Result<u32, String> {
    let text = text.trim();
    let number = match text.strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    };
    number
        .filter(|number| *number > 0)
        .ok_or_else(|| "The length must be a number of bytes, for example 256 or 0x100.".into())
}

fn no_match(end: Option<u32>) -> String {
    match end {
        Some(end) => {
            format!("No match up to {end:#010x}, where the memory ends. Try an earlier address.")
        }
        None => "No match in the next 2 MiB. Try another address.".into(),
    }
}

const WRONG_BYTES: &str = "Write hexadecimal bytes such as 01 A0, or a text in quotes.";

impl MemoryView {
    pub(super) fn tools(
        &self,
        connected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        type Run = fn(&mut MemoryView, &mut Window, &mut Context<MemoryView>);
        let button = |name: &'static str, about: &'static str, run: Run, cx: &mut Context<Self>| {
            Button::new(name)
                .debug_selector(|| format!("memory-{name}"))
                .ghost()
                .small()
                .label(name)
                .tooltip(about)
                .disabled(!connected)
                .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
        };
        h_flex()
            .flex_wrap()
            .gap_1()
            .child(button("Search", "Find bytes or a text", Self::search, cx))
            .child(button(
                "Fill",
                "Write the same bytes again and again",
                Self::fill,
                cx,
            ))
            .child(button(
                "Save",
                "Write a part of the memory to a file",
                Self::save,
                cx,
            ))
            .child(button(
                "Compare",
                "With a file that was saved here",
                Self::compare_file,
                cx,
            ))
            .child(button(
                "Check flash",
                "Compare the flash with the compiled program",
                Self::compare_program,
                cx,
            ))
    }

    fn shown_address(&self) -> String {
        match &self.memory {
            Some(memory) => format!("{:#010x}", memory.address),
            None => self.wanted.clone(),
        }
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let start = match &self.found {
            // The same search goes on behind the last result.
            Some((address, _)) => format!("{:#010x}", address.saturating_add(1)),
            None => self.shown_address(),
        };
        dialogs::ask_values(
            "Search memory",
            "Find next",
            vec![
                Field::new("Bytes", "01 A0, or a text in quotes", &self.searched),
                Field::new("From", "An address or a variable", &start),
            ],
            move |values, _, cx| {
                let data = parse_bytes(&values[0]).ok_or(WRONG_BYTES)?;
                let (text, address) = (values[0].clone(), values[1].clone());
                view.update(cx, |this, cx| {
                    this.searched = text;
                    this.find(address, data, cx);
                })
                .ok();
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(crate) fn find(&mut self, address: String, data: Vec<u8>, cx: &mut Context<Self>) {
        let length = data.len();
        let request = FindMemory {
            first_only: true,
            address,
            length: SEARCHED,
            data,
        };
        ask(
            &self.session,
            request,
            move |this: &mut Self, result, cx| match result {
                Ok(matches) => match (matches.found.first(), matches.end) {
                    (Some(address), _) => {
                        this.found = Some((*address, length));
                        this.comparison = None;
                        let start = page_for_match(*address);
                        this.show_later(format!("{start:#010x}"), cx);
                    }
                    (None, end) => {
                        this.found = None;
                        this.tell(&no_match(end), cx);
                    }
                },
                Err(failure) => {
                    this.found = None;
                    this.tell(&failure.message, cx);
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        dialogs::ask_values(
            "Fill memory",
            "Write",
            vec![
                Field::new("From", "An address or a variable", &self.shown_address()),
                Field::new("Length", "Number of bytes", "256"),
                Field::new("Bytes", "01 A0, or a text in quotes", "00"),
            ],
            move |values, _, cx| {
                let length = parse_length(&values[1])?;
                let data = parse_bytes(&values[2]).ok_or(WRONG_BYTES)?;
                let request = FillMemory {
                    address: values[0].clone(),
                    length,
                    data,
                };
                view.update(cx, |this, cx| {
                    ask(
                        &this.session,
                        request,
                        |this: &mut Self, result, cx| {
                            if let Err(failure) = result {
                                this.tell(&failure.message, cx);
                            }
                            this.read(cx);
                        },
                        cx,
                    );
                })
                .ok();
                Ok(())
            },
            window,
            cx,
        );
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        dialogs::ask_values(
            "Save memory",
            "Choose a file",
            vec![
                Field::new("From", "An address or a variable", &self.shown_address()),
                Field::new("Length", "Number of bytes", "1024"),
            ],
            move |values, _, cx| {
                let length = parse_length(&values[1])?;
                let address = values[0].clone();
                view.update(cx, |this, cx| this.save_to_file(address, length, cx))
                    .ok();
                Ok(())
            },
            window,
            cx,
        );
    }

    fn save_to_file(&mut self, address: String, length: u32, cx: &mut Context<Self>) {
        let project = self.session.read(cx).project().read(cx);
        let Some(folder) = project.folder().map(|folder| folder.to_owned()) else {
            return;
        };
        let answer = cx.prompt_for_new_path(&folder, Some("memory.bin"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(file))) = answer.await else {
                return;
            };
            let request = SaveMemory {
                address,
                length,
                file,
            };
            this.update(cx, |this, cx| {
                ask(
                    &this.session,
                    request,
                    |this: &mut Self, result, cx| match result {
                        Ok(()) => this.tell("The memory is saved.", cx),
                        Err(failure) => this.tell(&failure.message, cx),
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn compare_file(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let address = self.shown_address();
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Compare".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(files))) = answer.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let file = files.into_iter().next();
                this.compare(CompareMemory { address, file }, cx);
            })
            .ok();
        })
        .detach();
    }

    fn compare_program(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let (address, file) = (String::new(), None);
        self.compare(CompareMemory { address, file }, cx);
    }

    pub(crate) fn compare(&mut self, request: CompareMemory, cx: &mut Context<Self>) {
        ask(
            &self.session,
            request,
            |this: &mut Self, result, cx| match result {
                Ok(result) => {
                    this.comparison = Some(result);
                    cx.notify();
                }
                Err(failure) => {
                    // It would belong to another file or address.
                    this.comparison = None;
                    this.tell(&failure.message, cx);
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// Shows a short message. There is no window in answers of the engine.
    pub(super) fn tell(&mut self, text: &str, cx: &mut Context<Self>) {
        let (text, window) = (super::session::sentence(text), self.window);
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    window.push_notification(Notification::info(text), cx);
                })
                .ok();
        });
    }

    /// The result of a comparison, in place of the bytes.
    pub(super) fn differences(
        &self,
        result: &Comparison,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let (hover, warning) = (cx.theme().secondary_hover, cx.theme().warning);
        let title = match result.differences.len() {
            0 => format!("All {} bytes are equal.", result.compared),
            1 => format!("1 difference in {} bytes", result.compared),
            count => format!("{count} differences in {} bytes", result.compared),
        };
        let digits = |bytes: &[u8]| {
            let shown = bytes.iter().take(16).map(|byte| format!("{byte:02X}"));
            shown.collect::<Vec<_>>().join(" ")
        };
        let rows = result.differences.iter().enumerate().map(|(index, entry)| {
            let address = entry.address;
            h_flex()
                .id(("difference", index))
                .h(px(21.))
                .px_4()
                .gap_5()
                .cursor_pointer()
                .hover(|row| row.bg(hover))
                .child(div().text_color(muted).child(format!("{address:08X}")))
                .child(div().w(px(390.)).child(digits(&entry.wanted)))
                .child(div().text_color(warning).child(digits(&entry.found)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.comparison = None;
                    this.go_to(format!("{:#010x}", address & !0xF), window, cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        let header = (!rows.is_empty()).then(|| {
            h_flex()
                .px_4()
                .gap_5()
                .text_color(muted)
                .child(div().w(px(62.)).child("Address"))
                .child(div().w(px(390.)).child("Expected"))
                .child("On the chip")
        });
        v_flex()
            .child(
                h_flex()
                    .px_4()
                    .pb_2()
                    .gap_2()
                    .font_family(cx.theme().font_family.clone())
                    .child(title)
                    .child(
                        Button::new("close-comparison")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Back to the memory")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.comparison = None;
                                cx.notify();
                            })),
                    ),
            )
            .children(header)
            .children(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::{page_for_match, parse_bytes, parse_length};

    #[test]
    fn memory_search_keeps_the_page_inside_the_region() {
        assert_eq!(page_for_match(0x2000_0008), 0x2000_0000);
        assert_eq!(page_for_match(0x2000_0123), 0x2000_0100);
        assert_eq!(page_for_match(0x2001_ffff), 0x2001_ff00);
        assert_eq!(page_for_match(u32::MAX), 0xffff_ff00);
    }

    #[test]
    fn bytes_can_be_numbers_or_text() {
        assert_eq!(parse_bytes("01 a0"), Some(vec![1, 0xA0]));
        assert_eq!(parse_bytes("0x01A0"), Some(vec![1, 0xA0]));
        assert_eq!(parse_bytes("\"ok\""), Some(b"ok".to_vec()));
        assert_eq!(parse_bytes(""), None);
        assert_eq!(parse_bytes("1"), None);
        assert_eq!(parse_bytes("\""), None);
    }

    #[test]
    fn lengths_can_be_hexadecimal() {
        assert_eq!(parse_length("0x100"), Ok(256));
        assert_eq!(parse_length(" 12 "), Ok(12));
        assert!(parse_length("0").is_err() && parse_length("x").is_err());
    }
}
