//! Shows the licence of a vendor, in the place of the list of tools and not in
//! a dialog above it. Only the user can accept it.

use crate::busy::working;
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tools::Tool;

use crate::question::{Tone, note};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Back,
    /// Install only the programs without a licence.
    Others,
    Accept,
}

type Source = fn(Tool) -> std::io::Result<String>;

pub(crate) struct Licence {
    tool: Tool,
    source: Source,
    /// Other programs wait too.
    others: bool,
    text: Option<Result<Vec<SharedString>, String>>,
}

impl EventEmitter<Answer> for Licence {}

impl Licence {
    pub fn new(tool: Tool, source: Source, others: bool, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            tool,
            source,
            others,
            text: None,
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.text = None;
        let (tool, source) = (self.tool, self.source);
        let loading = cx.background_executor().spawn(async move { source(tool) });
        cx.spawn(async move |this, cx| {
            let text = loading.await;
            this.update(cx, |this, cx| {
                this.text = Some(match text {
                    Ok(text) => Ok(paragraphs(&text)),
                    Err(error) => Err(error.to_string()),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn is_shown(&self) -> bool {
        matches!(self.text, Some(Ok(_)))
    }

    fn answer(&self, answer: Answer, cx: &mut Context<Self>) {
        // What was not shown cannot be accepted.
        if answer != Answer::Accept || self.is_shown() {
            cx.emit(answer);
        }
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, answer: Answer, cx: &mut Context<Self>| {
            Button::new(id).on_click(cx.listener(move |this, _, _, cx| this.answer(answer, cx)))
        };
        let back = button("licence-back", Answer::Back, cx).label("Back");
        let others = button("licence-others", Answer::Others, cx).label("Install only the others");
        let accept = button("licence-accept", Answer::Accept, cx)
            .primary()
            .label("Accept and install")
            .disabled(!self.is_shown());
        h_flex()
            .gap_2()
            .child(back)
            .child(div().flex_1())
            .when(self.others, |row| row.child(others))
            .child(accept)
    }
}

/// The lines of a paragraph that was broken for a terminal belong together, but
/// lists and titles do not. So only empty lines are taken out.
fn paragraphs(text: &str) -> Vec<SharedString> {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.map(|line| line.to_owned().into()).collect()
}

impl Render for Licence {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = tools::licence(self.tool).unwrap_or_default();
        let head = note(
            Tone::Info,
            format!("{} has a licence: {name}", self.tool.name()),
            "The vendor asks for this before the download. The program stays theirs, and is not \
             a part of Blinkwright.",
            cx,
        );
        let text = match &self.text {
            None => v_flex().text_sm().child(working("Loading the licence")),
            Some(Err(error)) => v_flex()
                .gap_2()
                .items_start()
                .child(note(
                    Tone::Warning,
                    "The licence could not be loaded",
                    format!("Check the connection to the internet. {error}"),
                    cx,
                ))
                .child(
                    Button::new("licence-again")
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                ),
            Some(Ok(lines)) => v_flex().child(
                v_flex()
                    .id("licence-text")
                    .h(px(280.))
                    .p_3()
                    .gap_2()
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius)
                    .text_sm()
                    .children(lines.iter().map(|line| div().child(line.clone()))),
            ),
        };
        v_flex()
            .gap_3()
            .child(head)
            .child(text)
            .child(self.buttons(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui_kit::{AppContext as _, TestAppContext};

    use super::{Answer, Licence, paragraphs};

    #[gpui_kit::test]
    fn accepts_only_a_licence_that_was_shown(cx: &mut TestAppContext) {
        let offline = |_| Err(std::io::Error::other("offline"));
        let view = cx.new(|cx| Licence::new(tools::Tool::StProgrammer, offline, true, cx));
        let answer = Rc::new(Cell::new(None));
        let noted = answer.clone();
        cx.update(|cx| {
            cx.subscribe(&view, move |_, answer, _| noted.set(Some(*answer)))
                .detach();
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| view.answer(Answer::Accept, cx));
        cx.run_until_parked();
        assert_eq!(answer.get(), None);
        view.update(cx, |view, cx| view.answer(Answer::Others, cx));
        cx.run_until_parked();
        assert_eq!(answer.get(), Some(Answer::Others));
        view.update(cx, |view, cx| {
            view.source = |_| Ok("All rights\n\nreserved".into());
            view.load(cx);
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| view.answer(Answer::Accept, cx));
        cx.run_until_parked();
        assert_eq!(answer.get(), Some(Answer::Accept));
    }

    #[test]
    fn keeps_every_line_with_text() {
        assert_eq!(paragraphs(" a\n\n\nb \n"), ["a", "b"]);
    }
}
