//! All devices at the left, by what they are for.

use api::{Device, DeviceTree};
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};

use super::{DevicesView, Filter};
use crate::preferences::controls::muted;

impl DevicesView {
    /// The devices that the user wants to see. A search looks at all of them.
    pub(super) fn found<'a>(&self, tree: &'a DeviceTree, cx: &App) -> Vec<&'a Device> {
        let words = self.words(cx);
        let is_wanted = |device: &&Device| {
            device.matches(&words)
                && match self.filter {
                    Filter::On => device.on || !words.is_empty() || self.is_changed(device, None),
                    Filter::All => true,
                    Filter::Changed => self.is_changed(device, None),
                }
        };
        tree.devices.iter().filter(is_wanted).collect()
    }

    pub(super) fn list(
        &self,
        found: &[&Device],
        chosen: Option<&Device>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut list = v_flex()
            .id("device-list")
            .w(px(340.))
            .flex_none()
            .p_2()
            .gap(px(1.))
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll();
        if found.is_empty() {
            let text = match self.filter {
                Filter::Changed => "Nothing is changed yet.",
                _ => "No device found. Try another word.",
            };
            return list.child(muted(text, cx).p_2());
        }
        let mut group = "";
        for device in found {
            if device.group != group {
                group = &device.group;
                list = list.child(
                    div()
                        .flex_none()
                        .px_2()
                        .pt_3()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().muted_foreground)
                        .child(group.to_owned()),
                );
            }
            let is_chosen = chosen.is_some_and(|one| one.path == device.path);
            list = list.child(self.item(device, is_chosen, cx));
        }
        list
    }

    fn item(&self, device: &Device, is_chosen: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let path = device.path.clone();
        let hover = cx.theme().sidebar_accent;
        let (muted, primary) = (cx.theme().muted_foreground, cx.theme().primary);
        let is_changed = self.is_changed(device, None);
        let mark = if self.is_new(device) {
            "new"
        } else {
            "changed"
        };
        h_flex()
            .id(SharedString::from(format!("device-{path}")))
            .flex_none()
            .px_2()
            .py_1()
            .gap_2()
            .rounded(px(5.))
            .cursor_pointer()
            .hover(|item| item.bg(hover))
            .when(is_chosen, |item| item.bg(hover))
            .child(lamp(device.on, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .when(is_chosen, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .when(!device.on, |name| name.text_color(muted))
                            .child(device.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(muted)
                            .child(device.title.clone()),
                    ),
            )
            .when(is_changed, |item| {
                item.child(div().text_xs().text_color(primary).child(mark))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = Some(path.clone());
                this.open = None;
                this.shows_all = false;
                this.adding = None;
                cx.notify();
            }))
    }
}

/// Filled if the device is on, so that it also helps without colors.
pub(super) fn lamp(on: bool, cx: &App) -> Div {
    let color = if on {
        cx.theme().green
    } else {
        cx.theme().muted_foreground
    };
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .border_1()
        .border_color(color)
        .when(on, |lamp| lamp.bg(color))
}
