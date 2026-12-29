//! The parts of which all settings are made.

use std::rc::Rc;

use gpui_kit::{
    base,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState},
        switch::Switch,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::Settings;

use super::change;

pub fn title(text: &'static str, description: &'static str, cx: &App) -> Div {
    v_flex()
        .pb_3()
        .gap_1()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .child(text),
        )
        .child(muted(description, cx))
}

pub fn heading(text: &'static str, cx: &App) -> Div {
    div()
        .pt_4()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub fn row(
    title: &'static str,
    description: Option<&'static str>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    h_flex()
        .min_h(px(44.))
        .py_1()
        .gap_4()
        .justify_between()
        .child(
            v_flex()
                .flex_1()
                // A long description takes more lines, not the place of the control.
                .min_w_0()
                .text_sm()
                .child(title)
                .when_some(description, |text, description| {
                    text.child(muted(description, cx))
                }),
        )
        .child(
            div()
                .flex_none()
                .debug_selector(move || format!("control of {title}"))
                .child(control),
        )
}

pub fn switch(
    id: &'static str,
    on: bool,
    set: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Switch::new(id)
        .checked(on)
        .on_click(move |on, window, cx| set(*on, window, cx))
}

/// A switch for a setting of the user.
pub fn setting(id: &'static str, on: bool, set: fn(&mut Settings, bool)) -> impl IntoElement {
    switch(id, on, move |on, window, cx| {
        change(window, cx, |settings| set(settings, on));
    })
}

pub fn choice(
    id: &'static str,
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: usize,
    set: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    TabBar::new(id)
        .segmented()
        .small()
        .selected_index(selected)
        .on_click(move |index, window, cx| set(*index, window, cx))
        .children(labels.into_iter().map(|label| Tab::new().label(label)))
}

/// One of several possibilities, as a line that can be clicked.
pub fn option(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    description: Option<SharedString>,
    chosen: bool,
    choose: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (hover, primary) = (theme.sidebar_accent, theme.primary);
    let name = name.into();
    h_flex()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(name.clone())
        .aria_toggled(chosen.into())
        .when_some(description.clone(), |line, text| {
            line.aria_description(text)
        })
        .flex_none()
        .min_h(px(34.))
        .px_3()
        .py_1()
        .gap_3()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|line| line.bg(hover))
        .when(chosen, |line| line.bg(primary.opacity(0.12)))
        .child(div().flex_none().size(px(16.)).when(chosen, |mark| {
            mark.child(Icon::new(IconName::Check).small().text_color(primary))
        }))
        .child(
            v_flex()
                .flex_1()
                .overflow_hidden()
                .text_sm()
                .child(div().truncate().child(name))
                .children(description.map(|text| muted(text, cx).truncate())),
        )
        .on_click(move |_, window, cx| choose(window, cx))
}

/// A text setting. `set` is called after each change.
pub fn text_input(
    value: &str,
    placeholder: impl Into<SharedString>,
    set: impl Fn(String, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let value = SharedString::from(value);
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    });
    let set = Rc::new(set);
    cx.subscribe(&input, move |input, event, cx| {
        if matches!(event, InputEvent::Change) {
            let text = input.read(cx).value().trim().to_owned();
            set(text, cx);
        }
    })
    .detach();
    input
}

pub fn text_field(
    title: &'static str,
    description: &'static str,
    input: &Entity<InputState>,
    cx: &App,
) -> Div {
    v_flex()
        .py_2()
        .gap_1()
        .text_sm()
        .child(title)
        .child(muted(description, cx))
        .child(
            div()
                .debug_selector(|| format!("field-{title}"))
                .child(Input::new(input).font_family(cx.theme().mono_font_family.clone())),
        )
}

/// An entry of the list at the left of a dialog.
pub fn nav_item(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    name: &'static str,
    chosen: bool,
    cx: &App,
) -> base::Tab {
    let theme = cx.theme();
    let (accent, muted, foreground) = (
        theme.sidebar_accent,
        theme.muted_foreground,
        theme.foreground,
    );
    let ring = BoxShadow {
        color: theme.ring,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: true,
    };
    base::Tab::new(id)
        .selected(chosen)
        .accessibility_label(name)
        .focus_visible(|item| item.shadow(vec![ring]))
        .justify_start()
        .h(px(30.))
        .px_2()
        .gap_2()
        .rounded(px(6.))
        .text_sm()
        .text_color(if chosen { foreground } else { muted })
        .cursor_pointer()
        .hover(|item| item.bg(accent))
        .when(chosen, |item| item.bg(accent))
        .child(icon.into().small())
        .child(name)
}

/// Holds these lines. The Tab key enters it, and the arrows go through it.
pub fn nav_list(id: impl Into<ElementId>) -> base::Tabs {
    let list = base::Tabs::new(id).axis(Axis::Vertical);
    list.flex().flex_col().size_full().gap(px(2.))
}

/// The common shape of the settings and of the guide: a list at the left, the
/// content at the right.
pub fn two_columns(nav: impl IntoElement, content: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .items_start()
        .h(px(580.))
        .child(
            div()
                .w(px(200.))
                .h_full()
                .flex_none()
                .p_3()
                .bg(cx.theme().sidebar)
                .border_r_1()
                .border_color(cx.theme().border)
                .child(nav),
        )
        .child(div().flex_1().h_full().overflow_hidden().child(content))
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::option;
    use gpui_kit::{
        Context, InteractiveElement, IntoElement, ParentElement, Render,
        StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext, Window,
        component::v_flex, px,
    };
    #[gpui_kit::test]
    fn scrolling_options_keep_both_lines(cx: &mut TestAppContext) {
        struct List;
        impl Render for List {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                v_flex()
                    .id("test-list")
                    .w(px(400.))
                    .h(px(120.))
                    .overflow_y_scroll()
                    .children((0usize..10).map(|i| {
                        option(
                            ("chip", i),
                            "STM32F401RE",
                            Some("512K flash · 96K RAM".into()),
                            false,
                            |_, _| {},
                            cx,
                        )
                        .debug_selector(|| format!("row-{i}"))
                    }))
            }
        }
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let window = cx.add_window(|_, _| List);
        let mut view = VisualTestContext::from_window(window.into(), cx);
        view.run_until_parked();
        let first = view.debug_bounds("row-0").unwrap();
        let next = view.debug_bounds("row-1").unwrap();
        assert!(next.origin.y - first.origin.y >= px(40.));
    }
}
