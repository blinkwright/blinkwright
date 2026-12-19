//! Questions to the user.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    component::{
        WindowExt as _,
        button::{Button, ButtonVariant, ButtonVariants as _},
        dialog::DialogFooter,
        input::{Input, InputState},
        notification::Notification,
    },
    *,
};

/// Asks for the name of a file or folder.
pub fn ask_name(
    title: &'static str,
    button: &'static str,
    value: &str,
    accept: impl Fn(&str, &mut Window, &mut App) -> Result<(), String> + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let accept = move |name: &str, window: &mut Window, cx: &mut App| {
        valid_name(name)?;
        accept(name, window, cx)
    };
    ask_value(title, button, value, accept, window, cx);
}

/// Asks for a text. The dialog stays open while `accept` returns an error.
pub fn ask_value(
    title: impl Into<SharedString>,
    button: &'static str,
    value: &str,
    accept: impl Fn(&str, &mut Window, &mut App) -> Result<(), String> + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, value) = (title.into(), SharedString::from(value));
    let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
    let needs_focus = Cell::new(true);
    let accept = Rc::new(accept);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        if needs_focus.replace(false) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let (typed, accept) = (input.clone(), accept.clone());
        dialog
            .confirm()
            .title(title.clone())
            .ok_text(button)
            .child(Input::new(&input))
            .on_ok(move |_, window, cx| {
                let name = typed.read(cx).value().trim().to_owned();
                if let Err(message) = accept(&name, window, cx) {
                    window.push_notification(Notification::error(message), cx);
                    return false;
                }
                true
            })
    });
}

/// `/` is allowed and makes folders.
fn valid_name(name: &str) -> Result<(), String> {
    let wrong = |part: &str| {
        part.is_empty()
            || part == "."
            || part == ".."
            || part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            || part.ends_with(['.', ' '])
    };
    if name.split('/').any(wrong) {
        return Err("This name does not work on all systems.".into());
    }
    Ok(())
}

pub fn confirm(
    title: &'static str,
    description: String,
    button: &'static str,
    on_yes: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_yes = Rc::new(on_yes);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let on_yes = on_yes.clone();
        dialog
            .confirm()
            .title(title)
            .description(description.clone())
            .ok_text(button)
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                on_yes(window, cx);
                true
            })
    });
}

/// Asks what to do with unsaved changes. The answer is whether to save them.
pub fn unsaved(
    names: &[SharedString],
    on_answer: impl Fn(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, description) = match names {
        [name] => (
            format!("Save the changes in {name}?"),
            "Without saving, they are lost.".to_owned(),
        ),
        _ => (
            format!("Save the changes in {} files?", names.len()),
            names.join(", "),
        ),
    };
    let on_answer = Rc::new(on_answer);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let answer = |save: bool| {
            let on_answer = on_answer.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                on_answer(save, window, cx);
            }
        };
        dialog
            .title(title.clone())
            .description(description.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("discard")
                            .ghost()
                            .label("Do not save")
                            .on_click(answer(false)),
                    )
                    .child(
                        Button::new("cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label("Save")
                            .on_click(answer(true)),
                    ),
            )
    });
}

#[cfg(test)]
mod tests {
    use super::valid_name;

    #[test]
    fn names_work_on_all_systems() {
        for name in ["main.c", "drivers/adc.h", "più.c", ".clang-format"] {
            assert!(valid_name(name).is_ok(), "{name}");
        }
        for name in ["", "a//b", "../x", "/etc", "a:b", "a ", "dir/"] {
            assert!(valid_name(name).is_err(), "{name}");
        }
    }
}
