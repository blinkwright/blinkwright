//! One device: whether it is on, its pins and its settings.

use api::{Device, DeviceKind, DevicePin, DeviceProperty};
use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        switch::Switch,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{DevicesView, STATUS, status};
use crate::{
    config_view::{badge, flowing},
    debug::mono,
    preferences::controls::muted,
};

impl DevicesView {
    pub(super) fn detail(&self, device: &Device, cx: &mut Context<Self>) -> Stateful<Div> {
        let help = flowing(&device.help);
        let has_more = !help.trim_end_matches('.').is_empty()
            && help.trim_end_matches('.') != device.title.trim_end_matches('.');
        v_flex()
            .id(SharedString::from(format!("detail-{}", device.path)))
            .flex_1()
            .min_w_0()
            .px_5()
            .py_4()
            .gap_4()
            .overflow_y_scroll()
            .child(self.top(device, cx))
            .when(!device.pins.is_empty(), |page| {
                page.child(pins(&device.pins, cx))
            })
            .child(self.settings(device, cx))
            .when(has_more, |page| {
                page.child(
                    v_flex()
                        .flex_none()
                        .gap_1()
                        .child(headline("About"))
                        .child(div().text_sm().child(help)),
                )
            })
    }

    fn top(&self, device: &Device, cx: &mut Context<Self>) -> Div {
        let path = device.path.clone();
        let is_changed = self.is_changed(device, Some(STATUS));
        let mut facts = Vec::new();
        if let Some(address) = device.address {
            facts.push(format!("Address {address:#010x}"));
        }
        if let Some(size) = device.size.filter(|_| device.group == "Memory") {
            facts.push(amount(size));
        }
        if !device.compatible.is_empty() {
            facts.push(device.compatible.clone());
        }
        let names = device.labels.iter().skip(1);
        let names: Vec<_> = names.chain(&device.uses).cloned().collect();
        v_flex()
            .flex_none()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(device.name.clone()),
                            )
                            .child(div().text_sm().child(device.title.clone())),
                    )
                    .when(is_changed, |line| {
                        line.child(badge("changed", cx.theme().primary))
                    })
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if device.on { "On" } else { "Off" }),
                    )
                    .child(
                        Switch::new("device-status")
                            .checked(device.on)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                this.change(&path, STATUS, status(*on), cx);
                            })),
                    ),
            )
            .when(!names.is_empty(), |view| {
                view.child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .text_sm()
                        .child("Used as")
                        .children(names.into_iter().map(|name| chip(name, cx))),
                )
            })
            .when(!facts.is_empty(), |view| {
                view.child(
                    div()
                        .font_family(mono(cx))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(facts.join("   ")),
                )
            })
    }

    fn settings(&self, device: &Device, cx: &mut Context<Self>) -> Div {
        let is_shown = |one: &&DeviceProperty| {
            one.is_set || self.shows_all || self.is_changed(device, Some(&one.name))
        };
        let shown: Vec<_> = device.properties.iter().filter(is_shown).collect();
        let others = device.properties.len() - shown.len();
        let is_empty = shown.is_empty();
        let rows: Vec<_> = shown
            .into_iter()
            .map(|property| self.setting(device, property, cx))
            .collect();
        v_flex()
            .flex_none()
            .child(headline("Settings"))
            .when(is_empty, |view| {
                view.child(muted("Nothing is set. The driver decides.", cx).py_1())
            })
            .children(rows)
            .when(others > 0, |view| {
                let label = match others {
                    1 => "Show 1 more that is not set".to_owned(),
                    count => format!("Show {count} more that are not set"),
                };
                view.child(
                    h_flex().pt_2().child(
                        Button::new("more-settings")
                            .small()
                            .label(label)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shows_all = true;
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    fn setting(&self, device: &Device, property: &DeviceProperty, cx: &mut Context<Self>) -> Div {
        let name = property.name.clone();
        let is_open = self.open.as_ref() == Some(&name);
        let is_changed = self.is_changed(device, Some(&name));
        let primary = cx.theme().primary;
        let undo = {
            let (path, name) = (device.path.clone(), name.clone());
            Button::new(SharedString::from(format!("undo-{name}")))
                .ghost()
                .xsmall()
                .icon(IconName::Undo)
                .tooltip("Back to the saved value")
                .on_click(cx.listener(move |this, _, _, cx| this.undo(&path, &name, cx)))
        };
        let line = h_flex()
            .min_h(px(40.))
            .gap_3()
            .child(
                h_flex()
                    .id(SharedString::from(format!("open-{name}")))
                    .flex_1()
                    .min_w_0()
                    .py_1()
                    .gap_2()
                    .text_sm()
                    .cursor_pointer()
                    .child(div().truncate().child(name.clone()))
                    .when(property.own && !is_changed, |line| {
                        line.child(badge("set here", cx.theme().muted_foreground))
                    })
                    .when(is_changed, |line| line.child(badge("changed", primary)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let is_open = this.open.as_ref() == Some(&name);
                        this.open = (!is_open).then(|| name.clone());
                        cx.notify();
                    })),
            )
            .when(is_changed, |line| line.child(undo))
            .child(self.control(device, property, cx));
        v_flex()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(is_changed, |row| {
                row.bg(primary.opacity(0.08)).px_2().rounded(px(4.))
            })
            .child(line)
            .when(is_open, |row| {
                let help = match property.help.is_empty() {
                    true => "Zephyr has no explanation for this.".to_owned(),
                    false => flowing(&property.help),
                };
                row.child(div().pb_3().text_sm().child(help))
            })
    }

    fn control(
        &self,
        device: &Device,
        property: &DeviceProperty,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = device.path.clone();
        let id = SharedString::from(format!("value-{}", property.name));
        let shown = match property.value.as_str() {
            "" => "not set".to_owned(),
            value => value.to_owned(),
        };
        if property.kind == DeviceKind::Switch {
            let name = property.name.clone();
            return Switch::new(id)
                .checked(property.value == "y")
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    this.change(&path, &name, if *on { "y" } else { "n" }, cx);
                }))
                .into_any_element();
        }
        if property.kind == DeviceKind::Other {
            return div()
                .max_w(px(260.))
                .truncate()
                .text_sm()
                .child(shown)
                .into_any_element();
        }
        if let Some((place, input)) = &self.editing
            && (&place.0, &place.1) == (&path, &property.name)
        {
            return div()
                .w(px(240.))
                .child(Input::new(input).small())
                .into_any_element();
        }
        let button = Button::new(id)
            .outline()
            .small()
            .max_w(px(260.))
            .child(div().font_family(mono(cx)).truncate().child(shown));
        if property.options.is_empty() {
            let property = property.clone();
            return button
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit(&path, &property, window, cx);
                }))
                .into_any_element();
        }
        let (view, property) = (cx.weak_entity(), property.clone());
        button
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for option in &property.options {
                    let (view, path) = (view.clone(), path.clone());
                    let (name, value) = (property.name.clone(), option.clone());
                    let item = PopupMenuItem::new(option.clone())
                        .checked(*option == property.value)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.change(&path, &name, &value, cx))
                                .ok();
                        });
                    menu = menu.item(item);
                }
                menu
            })
            .into_any_element()
    }
}

fn pins(pins: &[DevicePin], cx: &App) -> Div {
    let warning = cx.theme().warning;
    let rows = pins.iter().map(|pin| {
        let role = match pin.name.as_str() {
            "" => String::new(),
            _ => pin.role.clone(),
        };
        let name = if pin.name.is_empty() {
            &pin.role
        } else {
            &pin.name
        };
        h_flex()
            .min_h(px(28.))
            .gap_3()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .min_w(px(72.))
                    .font_family(mono(cx))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.clone()),
            )
            .child(div().child(role))
            .child(muted(pin.note.clone(), cx).flex_1())
            .when(!pin.shared.is_empty(), |row| {
                let text = format!("also {}", pin.shared.join(", "));
                row.child(div().text_color(warning).child(text))
            })
    });
    v_flex()
        .flex_none()
        .child(headline("Pins"))
        .children(rows.collect::<Vec<_>>())
}

fn headline(text: &'static str) -> Div {
    div()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn chip(name: String, cx: &App) -> Div {
    div()
        .px_2()
        .rounded(px(4.))
        .bg(cx.theme().secondary)
        .child(name)
}

fn amount(size: u64) -> String {
    match size {
        0..1024 => format!("{size} bytes"),
        _ if size.is_multiple_of(1024 * 1024) => format!("{} MB", size / 1024 / 1024),
        _ if size.is_multiple_of(1024) => format!("{} KB", size / 1024),
        _ => format!("{:.1} KB", size as f64 / 1024.),
    }
}
