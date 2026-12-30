//! Questions to the user.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        input::{Input, InputState},
        v_flex,
    },
    *,
};

use crate::{
    preferences::controls::text_field,
    question::{Question, Tone, error_note},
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
    let cancel = match crate::pages::has_page_below(window, cx) {
        true => "Back",
        false => "Cancel",
    };
    crate::pages::open_alert(window, cx, move |dialog, window, cx| {
        if needs_focus.replace(false) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let (typed, accept) = (input.clone(), accept.clone());
        dialog
            .confirm()
            .cancel_text(cancel)
            .title(title.clone())
            .ok_text(button)
            .child(Input::new(&input))
            .on_ok(move |_, window, cx| {
                let name = typed.read(cx).value().trim().to_owned();
                if let Err(message) = accept(&name, window, cx) {
                    window.push_notification(error_note(message), cx);
                    return false;
                }
                true
            })
    });
}

/// One text in [`ask_values`].
pub struct Field {
    name: &'static str,
    hint: &'static str,
    value: String,
}

impl Field {
    pub fn new(name: &'static str, hint: &'static str, value: &str) -> Self {
        Self {
            name,
            hint,
            value: value.into(),
        }
    }
}

/// Asks for several texts. The dialog stays open while `accept` returns an
/// error.
pub fn ask_values(
    title: &'static str,
    button: &'static str,
    fields: Vec<Field>,
    accept: impl Fn(&[String], &mut Window, &mut App) -> Result<(), String> + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let fields = fields.into_iter().map(|field| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(field.hint)
                .default_value(field.value)
        });
        (field.name, field.hint, input)
    });
    let fields: Rc<Vec<_>> = Rc::new(fields.collect());
    let needs_focus = Cell::new(true);
    let accept = Rc::new(accept);
    let cancel = match crate::pages::has_page_below(window, cx) {
        true => "Back",
        false => "Cancel",
    };
    crate::pages::open_alert(window, cx, move |dialog, window, cx| {
        if needs_focus.replace(false)
            && let Some((_, _, input)) = fields.first()
        {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let rows = fields.iter();
        let rows = rows.map(|(name, hint, input)| text_field(name, hint, input, cx));
        let rows: Vec<_> = rows.collect();
        let (typed, accept) = (fields.clone(), accept.clone());
        dialog
            .confirm()
            .cancel_text(cancel)
            .title(title)
            .ok_text(button)
            .child(v_flex().children(rows))
            .on_ok(move |_, window, cx| {
                let values = typed.iter().map(|(_, _, input)| input.read(cx).value());
                let values: Vec<String> = values.map(|value| value.trim().to_owned()).collect();
                if let Err(message) = accept(&values, window, cx) {
                    window.push_notification(error_note(message), cx);
                    return false;
                }
                true
            })
    });
}

/// `/` is allowed and makes folders.
pub(crate) fn valid_name(name: &str) -> Result<(), String> {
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

/// Asks what to do with unsaved changes. The answer is whether to save them.
pub fn unsaved(
    names: &[SharedString],
    on_answer: impl Fn(bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = match names {
        [name] => format!("Save the changes in {name}?"),
        _ => format!("Save the changes in {} files?", names.len()),
    };
    let mut question = Question::new(title);
    if names.len() > 1 {
        question = question.names(names.iter().cloned());
    }
    let question = question.note(Tone::Warning, "Without saving, the changes are lost", "");
    let on_answer = Rc::new(on_answer);
    // Enter belongs to the button that has the focus. It must never be the one
    // that loses the changes.
    let main_button = cx.focus_handle();
    let needs_focus = Cell::new(true);
    crate::pages::open_alert(window, cx, move |dialog, window, cx| {
        if needs_focus.replace(false) {
            main_button.focus(window, cx);
        }
        let answer = |save: bool| {
            let on_answer = on_answer.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                on_answer(save, window, cx);
            }
        };
        let save = on_answer.clone();
        let on_enter = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            save(true, window, cx);
            true
        };
        question.show(dialog, cx).on_ok(on_enter).footer(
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
                        .track_focus(&main_button)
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
