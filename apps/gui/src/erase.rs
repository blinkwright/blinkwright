//! Erases the whole flash of the chip, after a question. This also opens a
//! chip that is locked against debuggers.

use gpui_kit::{
    component::{WindowExt as _, notification::Notification},
    *,
};

use crate::{
    question::{Answer, Question, Tone, error_note},
    workbench::Workbench,
};

impl Workbench {
    pub(crate) fn ask_to_erase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chip) = self.chip_to_erase(window, cx) else {
            return;
        };
        let question = Question::new(format!("Erase the whole flash of the {chip}?"));
        self.ask_what_is_lost(question, chip, "Erase the flash", window, cx);
    }

    /// Comes by itself when a chip lets no debugger in.
    pub(crate) fn ask_to_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chip) = self.chip_to_erase(window, cx) else {
            return;
        };
        let why = if project::erases_settings(&chip) {
            "The chip lets no debugger in, so that nobody reads its program. New chips of Nordic \
             lock themselves when they get power. Only erasing opens them."
        } else {
            "The chip protects its flash, so that nobody reads its program. Only erasing opens it."
        };
        let question = Question::new(format!("The {chip} is locked. Erase it to unlock it?")).note(
            Tone::Info,
            "Nothing was changed so far",
            why,
        );
        self.ask_what_is_lost(question, chip, "Erase and unlock", window, cx);
    }

    fn chip_to_erase(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        if !self.is_ready(window, cx) {
            return None;
        }
        let folder = self.folder.clone()?;
        let project = project::Project::load(&folder).unwrap_or_default();
        let chip = project.chip(&folder);
        if project::can_erase(&chip) {
            return Some(chip);
        }
        let text =
            "Erasing a whole chip works only with an STM32, a Nordic chip or an ESP32 so far.";
        window.push_notification(Notification::warning(text), cx);
        None
    }

    fn ask_what_is_lost(
        &mut self,
        question: Question,
        chip: String,
        answer: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let question = question.note(
            Tone::Danger,
            "The program on the chip is lost",
            "Also data that it keeps in the flash, such as settings.",
        );
        let question = if project::erases_settings(&chip) {
            question.note(
                Tone::Danger,
                "The settings of the chip are lost",
                "Such as the pin for the reset, or keys that somebody stored there.",
            )
        } else if project::is_esp32(&chip) {
            question.note(
                Tone::Danger,
                "Bootloader, partitions and stored settings are lost",
                "Such as the Wi-Fi password. Upload writes the first two again. The eFuses stay.",
            )
        } else {
            question.note(
                Tone::Info,
                "Most option bytes stay",
                "A locked chip is open afterwards, and a J-Link can take write protection away.",
            )
        };
        let question = question.note(
            Tone::Safe,
            "Upload writes your program again",
            "What another program has stored does not come back.",
        );
        let view = cx.entity();
        let erase: Answer = Box::new(move |window, cx| {
            let chip = chip.clone();
            view.update(cx, |this, cx| this.erase_chip(chip, window, cx));
        });
        question.ask(vec![(answer, erase)], window, cx);
    }

    pub(crate) fn erase_chip(&mut self, chip: String, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer =
            move |_: &mut Self, result: Result<(), api::Failure>, cx: &mut Context<Self>| {
                cx.defer(move |cx| {
                    let shown = handle.update(cx, |_, window, cx| {
                        let note = match result {
                            Ok(()) => Notification::success("The flash is empty."),
                            Err(failure) => error_note(crate::debug::sentence(&failure.message)),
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
