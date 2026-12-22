//! Shows the option bytes and the protection of an STM32. Those that can be
//! changed ask for the new value, and then show what would happen.
use api::{
    EffectKind, OptionByte, OptionBytes, OptionChange, OptionGroup, OptionPlan, SetOptionBytes,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    debug::mono,
    dialogs::ask_value,
    preferences::controls::muted,
    question::{self, Answer, Question, Tone},
    workbench::Workbench,
};

impl Workbench {
    pub(crate) fn read_option_bytes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer = move |_: &mut Self,
                           result: Result<OptionBytes, api::Failure>,
                           cx: &mut Context<Self>| {
            let view = cx.entity();
            cx.defer(move |cx| {
                let shown = handle.update(cx, |_, window, cx| match result {
                    Ok(bytes) => show(view, bytes, window, cx),
                    Err(failure) => tell(&failure, window, cx),
                });
                shown.ok();
            });
        };
        crate::debug::ask(&self.session, api::GetOptionBytes {}, answer, cx);
    }

    /// Asks the engine what the change would do, and then the user.
    pub(crate) fn plan_option(
        &mut self,
        change: OptionChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = window.window_handle();
        let changes = vec![change];
        let wanted = changes.clone();
        let answer = move |_: &mut Self,
                           result: Result<OptionPlan, api::Failure>,
                           cx: &mut Context<Self>| {
            let (view, changes) = (cx.entity(), wanted.clone());
            cx.defer(move |cx| {
                let shown = handle.update(cx, |_, window, cx| match result {
                    Ok(plan) => confirm(&view, changes, &plan, window, cx),
                    Err(failure) => tell(&failure, window, cx),
                });
                shown.ok();
            });
        };
        crate::debug::ask(&self.session, api::PlanOptionBytes { changes }, answer, cx);
    }

    fn set_options(
        &mut self,
        request: SetOptionBytes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = window.window_handle();
        let answer = move |_: &mut Self,
                           result: Result<OptionBytes, api::Failure>,
                           cx: &mut Context<Self>| {
            let view = cx.entity();
            cx.defer(move |cx| {
                let shown = handle.update(cx, |_, window, cx| match result {
                    Ok(bytes) => {
                        let text = "The chip has the new option bytes.";
                        window.push_notification(Notification::success(text), cx);
                        show(view, bytes, window, cx);
                    }
                    Err(failure) => tell(&failure, window, cx),
                });
                shown.ok();
            });
        };
        crate::debug::ask(&self.session, request, answer, cx);
    }
}

fn tell(failure: &api::Failure, window: &mut Window, cx: &mut App) {
    let text = crate::debug::sentence(&failure.message);
    window.push_notification(Notification::error(text), cx);
}

fn confirm(
    view: &Entity<Workbench>,
    changes: Vec<OptionChange>,
    plan: &OptionPlan,
    window: &mut Window,
    cx: &mut App,
) {
    let mut question = Question::new("Change the option bytes?");
    for step in &plan.steps {
        let (from, to) = step.values();
        let meaning = step.to_meaning.clone().unwrap_or_default();
        question = question.change(step.name.clone(), from, to, meaning);
    }
    for effect in &plan.effects {
        let tone = match effect.kind {
            EffectKind::Loss => Tone::Danger,
            EffectKind::Warning => Tone::Warning,
            EffectKind::Note => Tone::Info,
        };
        question = question.note(tone, effect.headline.clone(), effect.detail.clone());
    }
    let back = plan.back.iter();
    let back: Vec<_> = back
        .map(|one| format!("{} back to 0x{:X}", one.name, one.value))
        .collect();
    // Otherwise the way back is a loss of its own, and is told above.
    if !plan.back_erases && !plan.erases {
        question = question.note(
            Tone::Safe,
            "This can be undone",
            format!("Set {}.", back.join(", ")),
        );
    }
    let label = if plan.erases {
        "Erase the chip and change"
    } else {
        "Change the option bytes"
    };
    let request = SetOptionBytes {
        changes,
        confirm: plan.confirm.clone(),
        erase: plan.erases,
    };
    let view = view.clone();
    let answer: Answer = Box::new(move |window, cx| {
        let request = request.clone();
        view.update(cx, |this, cx| this.set_options(request, window, cx));
    });
    question.ask(vec![(label, answer)], window, cx);
}

/// Offers the values that ST names, or asks for a number.
fn change(view: &Entity<Workbench>, option: &OptionByte, window: &mut Window, cx: &mut App) {
    if option.choices.is_empty() {
        return ask_number(view, option, window, cx);
    }
    let (view, option) = (view.clone(), option.clone());
    window.open_dialog(cx, move |dialog, _, _| {
        let others = option.choices.iter();
        let others = others.filter(|choice| choice.value != option.value);
        let buttons = others.map(|choice| {
            let (view, value, name) = (view.clone(), choice.value, option.name.clone());
            Button::new(("choice", value))
                .label(choice.meaning.clone())
                .on_click(move |_, window, cx| {
                    let name = name.clone();
                    let change = OptionChange { name, value };
                    window.close_dialog(cx);
                    view.update(cx, |this, cx| this.plan_option(change, window, cx));
                })
        });
        dialog
            .title(format!("New value of {}", option.name))
            .child(v_flex().gap_2().children(buttons))
    });
}

fn ask_number(view: &Entity<Workbench>, option: &OptionByte, window: &mut Window, cx: &mut App) {
    let (view, name) = (view.clone(), option.name.clone());
    let accept = move |text: &str, window: &mut Window, cx: &mut App| {
        let change = OptionChange {
            name: name.clone(),
            value: number(text).ok_or("Write a number, for example 0x1.")?,
        };
        view.update(cx, |this, cx| this.plan_option(change, window, cx));
        Ok(())
    };
    let title = format!("New value of {}", option.name);
    ask_value(title, "Continue", &option.hex(), accept, window, cx);
}

fn number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

fn show(view: Entity<Workbench>, bytes: OptionBytes, window: &mut Window, cx: &mut App) {
    let changeable = |group: &OptionGroup| group.options.iter().any(|option| option.changeable);
    let note = if bytes.groups.iter().any(changeable) {
        "This chip is emulated, so changes are safe to try. A new start brings back the first \
         values."
    } else {
        "Only shown. Blinkwright does not change the option bytes of this chip."
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let close = Button::new("options-close").primary().label("Close");
        let close = close.on_click(|_, window, cx| window.close_dialog(cx));
        let groups = bytes.groups.iter().map(|one| group(&view, one, cx));
        dialog
            .w(px(720.))
            .title(format!("Option bytes of the {}", bytes.chip))
            .child(
                v_flex()
                    .gap_3()
                    .children(protection(&bytes, cx))
                    .child(muted(note, cx))
                    .when(bytes.incomplete, |view| {
                        view.child(question::note(
                            Tone::Warning,
                            "This list is not complete",
                            OptionBytes::INCOMPLETE,
                            cx,
                        ))
                    })
                    .child(
                        v_flex()
                            .id("options")
                            .max_h(px(420.))
                            .gap_4()
                            .overflow_y_scroll()
                            .children(groups),
                    ),
            )
            .footer(DialogFooter::new().child(close))
    });
}

/// The first thing that everybody wants to know.
fn protection(bytes: &OptionBytes, cx: &App) -> Option<Div> {
    let mut all = bytes.groups.iter().flat_map(|group| &group.options);
    let option = all.find(|option| option.name == "RDP")?;
    let meaning = option.explained().to_owned();
    // Some families have other values. Their meaning is in the list.
    let (tone, headline) = match (option.width, option.value) {
        (8, 0xAA) => (Tone::Good, "The flash is not read-protected"),
        (8, 0xCC) => (Tone::Danger, "This chip is locked for ever"),
        (8, 0xBB) => (Tone::Warning, "The flash is read-protected"),
        _ => return None,
    };
    Some(question::note(tone, headline, meaning, cx))
}

fn group(view: &Entity<Workbench>, group: &OptionGroup, cx: &App) -> Div {
    let rows = group.options.iter().map(|option| row(view, option, cx));
    v_flex()
        .flex_none()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(group.name.clone()),
        )
        .children(rows)
}

fn row(view: &Entity<Workbench>, option: &OptionByte, cx: &App) -> Div {
    let code = |width, text: String| {
        div()
            .w(px(width))
            .flex_none()
            .font_family(mono(cx))
            .child(text)
    };
    let (view, chosen) = (view.clone(), option.clone());
    let button = Button::new(SharedString::from(format!("change-{}", option.name)))
        .xsmall()
        .label("Change…")
        .on_click(move |_, window, cx| {
            window.close_dialog(cx);
            change(&view, &chosen, window, cx);
        });
    h_flex()
        .items_start()
        .gap_4()
        .text_sm()
        .child(code(120., option.name.clone()).text_color(cx.theme().muted_foreground))
        .child(code(64., option.hex()).text_color(cx.theme().muted_foreground))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(option.explained().to_owned()),
        )
        .when(option.changeable, |row| row.child(button))
}

/// For a picture.
#[cfg(feature = "measure")]
pub(crate) fn offer_example(view: &Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let choice = |value, meaning: &str| api::OptionChoice {
        value,
        meaning: meaning.into(),
    };
    let option = OptionByte {
        name: "BOR_LEV".into(),
        description: String::new(),
        address: 0x4002_3C14,
        bit: 2,
        width: 2,
        value: 3,
        meaning: None,
        choices: vec![
            choice(0, "BOR Level 3 reset threshold level from 2.70 to 3.60 V"),
            choice(1, "BOR Level 2 reset threshold level from 2.40 to 2.70 V"),
        ],
        changeable: true,
    };
    change(view, &option, window, cx);
}
