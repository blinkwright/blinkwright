//! Shows the option bytes and the protection of an STM32. It only reads them.
use api::{OptionByte, OptionBytes, OptionGroup};
use gpui_kit::{
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{debug::mono, preferences::controls::muted, workbench::Workbench};

impl Workbench {
    pub(crate) fn read_option_bytes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer = move |_: &mut Self,
                           result: Result<OptionBytes, api::Failure>,
                           cx: &mut Context<Self>| {
            cx.defer(move |cx| {
                let shown = handle.update(cx, |_, window, cx| match result {
                    Ok(bytes) => show(bytes, window, cx),
                    Err(failure) => {
                        let text = crate::debug::sentence(&failure.message);
                        window.push_notification(Notification::error(text), cx);
                    }
                });
                shown.ok();
            });
        };
        crate::debug::ask(&self.session, api::GetOptionBytes {}, answer, cx);
    }
}

fn show(bytes: OptionBytes, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let note = "Only shown. Blinkwright does not change option bytes.";
        let close = Button::new("options-close").primary().label("Close");
        let close = close.on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .w(px(720.))
            .title(format!("Option bytes of the {}", bytes.chip))
            .child(
                v_flex()
                    .gap_3()
                    .child(muted(note, cx))
                    .when(bytes.incomplete, |view| {
                        view.child(muted(OptionBytes::INCOMPLETE, cx))
                    })
                    .child(
                        v_flex()
                            .id("options")
                            .max_h(px(420.))
                            .gap_4()
                            .overflow_y_scroll()
                            .children(bytes.groups.iter().map(|one| group(one, cx))),
                    ),
            )
            .footer(DialogFooter::new().child(close))
    });
}

fn group(group: &OptionGroup, cx: &App) -> Div {
    v_flex()
        .flex_none()
        .gap_1()
        .child(div().text_sm().child(group.name.clone()))
        .children(group.options.iter().map(|option| row(option, cx)))
}

fn row(option: &OptionByte, cx: &App) -> Div {
    let code = |width, text: String| {
        div()
            .w(px(width))
            .flex_none()
            .font_family(mono(cx))
            .child(text)
    };
    h_flex()
        .items_start()
        .gap_4()
        .text_xs()
        .child(code(130., option.name.clone()))
        .child(code(90., option.hex()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(cx.theme().muted_foreground)
                .child(option.explained().to_owned()),
        )
}
