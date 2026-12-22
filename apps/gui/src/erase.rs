//! Erases the whole flash of the chip, after a question.

use gpui_kit::{
    component::{WindowExt as _, notification::Notification},
    *,
};

use crate::{
    question::{Answer, Question, Tone},
    workbench::Workbench,
};

impl Workbench {
    pub(crate) fn ask_to_erase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(window, cx) {
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let chip = project::Project::load(&folder)
            .unwrap_or_default()
            .chip(&folder);
        if !project::can_erase(&chip) {
            let text = "Erasing a whole chip works only with an STM32 so far.";
            window.push_notification(Notification::warning(text), cx);
            return;
        }
        let question = Question::new(format!("Erase the whole flash of the {chip}?"))
            .note(
                Tone::Danger,
                "The program on the chip is lost",
                "Also data that it keeps in the flash, such as settings.",
            )
            .note(
                Tone::Info,
                "The option bytes stay",
                "Memory beside the chip stays too.",
            )
            .note(
                Tone::Safe,
                "Upload writes your program again",
                "What another program has stored does not come back.",
            );
        let view = cx.entity();
        let answer: Answer = Box::new(move |window, cx| {
            let chip = chip.clone();
            view.update(cx, |this, cx| this.erase_chip(chip, window, cx));
        });
        question.ask(vec![("Erase the flash", answer)], window, cx);
    }

    pub(crate) fn erase_chip(&mut self, chip: String, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer =
            move |_: &mut Self, result: Result<(), api::Failure>, cx: &mut Context<Self>| {
                cx.defer(move |cx| {
                    let shown = handle.update(cx, |_, window, cx| {
                        let note = match result {
                            Ok(()) => Notification::success("The flash is empty."),
                            Err(failure) => {
                                Notification::error(crate::debug::sentence(&failure.message))
                            }
                        };
                        window.push_notification(note, cx);
                    });
                    shown.ok();
                });
            };
        let request = api::EraseChip { confirm: chip };
        crate::debug::ask(&self.session, request, answer, cx);
    }
}
