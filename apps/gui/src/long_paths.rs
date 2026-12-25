//! Offers to allow long paths in Windows, after a build that failed without.

use gpui_kit::{
    component::{
        Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
    },
    *,
};

use crate::{
    question::{self, Answer, Question, Tone},
    workbench::Workbench,
};

impl Workbench {
    /// Above the output of the build that needs it.
    pub(crate) fn long_path_note(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let session = self.session.read(cx);
        let can_allow = |report: &api::BuildReport| report.can_allow_long_paths;
        if session.is_building() || !session.last_build().is_some_and(can_allow) {
            return None;
        }
        let headline = "Windows does not allow paths as long as those of this project";
        let detail = "Allow them, or move the project to a shorter folder, such as C:\\work.";
        let allow = Button::new("allow-long-paths")
            .small()
            .primary()
            .label("Allow long paths…")
            .on_click(cx.listener(|this, _, window, cx| this.ask_for_long_paths(window, cx)));
        let line = h_flex()
            .flex_none()
            .px_4()
            .gap_3()
            .child(div().flex_1().min_w_0().child(question::note(
                Tone::Warning,
                headline,
                detail,
                cx,
            )))
            .child(
                div()
                    .debug_selector(|| "allow-long-paths".into())
                    .child(allow),
            );
        Some(line)
    }

    pub(crate) fn ask_for_long_paths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let answer: Answer = Box::new(move |window, cx| {
            view.update(cx, |this, cx| this.allow_long_paths(window, cx));
        });
        Question::new("Allow long paths in Windows?")
            .lead("The project is then built again, in the folder where it is.")
            .change(
                "Longest path of a program",
                "259",
                "32767",
                "In letters. It holds for all programs of this computer that can use it.",
            )
            .note(
                Tone::Info,
                "Windows asks for the permission of an administrator",
                "It switches on LongPathsEnabled, a setting of Windows itself. Without an \
                 administrator, move the project to a shorter folder.",
            )
            .ask(vec![("Allow long paths", answer)], window, cx);
    }

    fn allow_long_paths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let work = cx
            .background_executor()
            .spawn(async { tools::allow_long_paths() });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| match result {
                // Another project can be open by now.
                Ok(()) if this.folder == folder => this.build(window, cx),
                Ok(()) => {}
                Err(why) => {
                    let note = Notification::error(format!("{why}.")).autohide(false);
                    window.push_notification(note, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
