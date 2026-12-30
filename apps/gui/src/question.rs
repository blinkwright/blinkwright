//! Questions before something happens. What matters most is seen first: what
//! changes, what is lost, and whether there is a way back.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::{AlertDialog, DialogFooter},
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

pub(crate) type Answer = Box<dyn Fn(&mut Window, &mut App)>;

/// An error in the corner of the window. It stays until the user closes it: who
/// looked elsewhere would believe that the button did nothing. The same error
/// takes the place of the one before.
pub(crate) fn error_note(message: impl Into<SharedString>) -> Notification {
    struct Failure;
    let message = message.into();
    Notification::error(message.clone())
        .id1::<Failure>(message)
        .autohide(false)
}

const WIDTH: f32 = 500.;
const CANCEL: &str = "Cancel";
/// More would push the answers out of the window.
const MOST_NAMES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tone {
    /// Something is lost, or cannot be undone.
    Danger,
    Warning,
    Info,
    /// Nothing is lost, or this is the way back.
    Safe,
    /// All is as it should be.
    Good,
    /// Something goes on, and the user only has to wait.
    Busy,
}

impl Tone {
    fn icon(self) -> IconName {
        match self {
            Self::Danger | Self::Warning => IconName::TriangleAlert,
            Self::Info | Self::Busy => IconName::Info,
            Self::Safe => IconName::Undo,
            Self::Good => IconName::CircleCheck,
        }
    }

    fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Self::Danger => theme.danger,
            Self::Warning => theme.warning,
            Self::Info | Self::Busy => theme.muted_foreground,
            Self::Safe | Self::Good => theme.success,
        }
    }
}

#[derive(Clone)]
enum Part {
    /// A value before and after.
    Change {
        name: SharedString,
        from: SharedString,
        to: SharedString,
        meaning: SharedString,
    },
    /// Files or programs that the question is about.
    Names(Vec<SharedString>),
    Note {
        tone: Tone,
        headline: SharedString,
        detail: SharedString,
    },
}

/// A question, made of one sentence and the facts for the decision.
#[derive(Clone)]
pub(crate) struct Question {
    title: SharedString,
    lead: SharedString,
    parts: Vec<Part>,
    cancel: &'static str,
}

impl Question {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            lead: SharedString::default(),
            parts: Vec::new(),
            cancel: CANCEL,
        }
    }

    /// One short sentence under the title.
    pub fn lead(mut self, text: impl Into<SharedString>) -> Self {
        self.lead = text.into();
        self
    }

    pub fn change(
        mut self,
        name: impl Into<SharedString>,
        from: impl Into<SharedString>,
        to: impl Into<SharedString>,
        meaning: impl Into<SharedString>,
    ) -> Self {
        self.parts.push(Part::Change {
            name: name.into(),
            from: from.into(),
            to: to.into(),
            meaning: meaning.into(),
        });
        self
    }

    pub fn names(mut self, names: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        let mut names: Vec<SharedString> = names.into_iter().map(Into::into).collect();
        let more = names.len().saturating_sub(MOST_NAMES);
        if more > 0 {
            names.truncate(MOST_NAMES);
            names.push(format!("and {more} more").into());
        }
        self.parts.push(Part::Names(names));
        self
    }

    /// The headline alone must be enough to decide. `detail` can be empty.
    pub fn note(
        mut self,
        tone: Tone,
        headline: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> Self {
        self.parts.push(Part::Note {
            tone,
            headline: headline.into(),
            detail: detail.into(),
        });
        self
    }

    /// The word for doing nothing.
    pub fn cancel(mut self, label: &'static str) -> Self {
        self.cancel = label;
        self
    }

    fn is_dangerous(&self) -> bool {
        let danger = |part: &Part| {
            matches!(
                part,
                Part::Note {
                    tone: Tone::Danger,
                    ..
                }
            )
        };
        self.parts.iter().any(danger)
    }

    fn body(&self, cx: &App) -> Div {
        let has_lead = !self.lead.is_empty();
        v_flex()
            .debug_selector(|| "question".into())
            .gap_3()
            .when(has_lead, |body| {
                body.child(div().text_sm().child(self.lead.clone()))
            })
            .children(self.parts.iter().map(|part| part.view(cx)))
    }

    /// Everything but the answers.
    pub fn show(&self, dialog: AlertDialog, cx: &App) -> AlertDialog {
        dialog
            .width(px(WIDTH))
            .title(self.title.clone())
            .child(self.body(cx))
    }

    /// Asks. The answers say what they do, and the last one is the main one. It
    /// has the focus, so Enter chooses it, unless something is lost. Then it is
    /// red, and Enter goes back.
    pub fn ask(self, answers: Vec<(&'static str, Answer)>, window: &mut Window, cx: &mut App) {
        let answers = Rc::new(answers);
        // It took the place of a page, and leads back there.
        let leads_back = crate::pages::has_page_below(window, cx) && self.cancel == CANCEL;
        let main_button = cx.focus_handle();
        let needs_focus = Cell::new(!self.is_dangerous() && !answers.is_empty());
        crate::pages::open_alert(window, cx, move |dialog, window, cx| {
            if needs_focus.replace(false) {
                main_button.focus(window, cx);
            }
            let dangerous = self.is_dangerous();
            let last = answers.len().saturating_sub(1);
            let buttons = (0..answers.len()).map(|index| {
                let all = answers.clone();
                let button = Button::new(("answer", index)).label(answers[index].0);
                let button = match index == last {
                    // The usual red button is pale, and here it matters most.
                    true if dangerous => button
                        .danger()
                        .bg(cx.theme().danger)
                        .text_color(cx.theme().background),
                    true => button.primary().track_focus(&main_button),
                    false => button,
                };
                button.on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    (all[index].1)(window, cx);
                })
            });
            let cancel = Button::new("cancel");
            let cancel = match leads_back {
                true => cancel.icon(IconName::ArrowLeft).label("Back"),
                false => cancel.label(self.cancel),
            };
            let cancel = if answers.is_empty() {
                cancel.primary()
            } else {
                cancel.ghost()
            };
            let cancel = cancel.on_click(|_, window, cx| window.close_dialog(cx));
            let main = answers.clone();
            self.show(dialog, cx)
                .on_ok(move |_, window, cx| {
                    // Enter must not lose anything by mistake.
                    if dangerous {
                        return false;
                    }
                    if let Some((_, answer)) = main.last() {
                        answer(window, cx);
                    }
                    true
                })
                .footer(DialogFooter::new().child(cancel).children(buttons))
        });
    }
}

impl Part {
    fn view(&self, cx: &App) -> Div {
        match self {
            Self::Change {
                name,
                from,
                to,
                meaning,
            } => change(name, from, to, meaning, cx),
            Self::Names(names) => framed(cx)
                .font_family(cx.theme().mono_font_family.clone())
                .text_xs()
                .gap_1()
                .children(
                    names
                        .iter()
                        .map(|name| div().truncate().child(name.clone())),
                ),
            Self::Note {
                tone,
                headline,
                detail,
            } => note(*tone, headline.clone(), detail.clone(), cx),
        }
    }
}

fn framed(cx: &App) -> Div {
    v_flex()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
}

fn change(
    name: &SharedString,
    from: &SharedString,
    to: &SharedString,
    meaning: &SharedString,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let values = h_flex()
        .gap_2()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(16.))
        .child(div().text_color(muted).child(from.clone()))
        .child(Icon::new(IconName::ArrowRight).small().text_color(muted))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.primary)
                .child(to.clone()),
        );
    framed(cx)
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.clone()),
                )
                .child(values),
        )
        .when(!meaning.is_empty(), |view| {
            view.child(div().text_sm().child(meaning.clone()))
        })
}

/// A problem or a warning in one sentence.
pub(crate) fn notice(tone: Tone, text: impl Into<SharedString>, cx: &App) -> Div {
    note(tone, SharedString::default(), text, cx)
}

/// A fact that must be seen, also outside of questions.
pub(crate) fn note(
    tone: Tone,
    headline: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let (headline, detail) = (headline.into(), detail.into());
    let color = tone.color(cx);
    let quiet = matches!(tone, Tone::Info | Tone::Busy);
    let icon = match tone {
        Tone::Busy => crate::busy::hourglass().into_any_element(),
        _ => Icon::new(tone.icon()).small().into_any_element(),
    };
    h_flex()
        .items_start()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(color.opacity(if quiet { 0.25 } else { 0.5 }))
        .when(!quiet, |view| view.bg(color.opacity(0.1)))
        .child(div().flex_none().pt(px(2.)).text_color(color).child(icon))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .text_sm()
                .when(!headline.is_empty(), |view| {
                    view.child(div().font_weight(FontWeight::SEMIBOLD).child(headline))
                })
                .when(!detail.is_empty(), |view| {
                    view.child(
                        div()
                            .text_color(cx.theme().foreground.opacity(0.8))
                            .child(detail),
                    )
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{MOST_NAMES, Part, Question, Tone};

    #[test]
    fn only_losses_make_the_answer_red() {
        let question = Question::new("Go on?")
            .note(Tone::Warning, "Look", "")
            .note(Tone::Safe, "There is a way back", "");
        assert!(!question.is_dangerous());
        let question = question.note(Tone::Danger, "All is lost", "");
        assert!(question.is_dangerous());
    }

    #[test]
    fn long_lists_end_with_their_number() {
        let names = (0..MOST_NAMES + 3).map(|index| index.to_string());
        let question = Question::new("Trust them?").names(names);
        let Part::Names(names) = &question.parts[0] else {
            panic!("no names");
        };
        assert_eq!(names.len(), MOST_NAMES + 1);
        assert_eq!(names[MOST_NAMES], "and 3 more");
    }
}
