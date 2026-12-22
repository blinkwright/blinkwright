//! The memory view as a list of the variables that are in the memory.

use api::{Assign, Cell, DescribeMemory, Format, Memory};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, h_flex,
        tab::{Tab, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{memory::MemoryView, session::ask, size_text};
use crate::dialogs;

impl MemoryView {
    pub(super) fn kind_of_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        TabBar::new("memory-kind")
            .segmented()
            .xsmall()
            .selected_index(usize::from(self.as_variables))
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.show_variables(*index == 1, cx);
            }))
            .children(["Bytes", "Variables"].map(|name| Tab::new().label(name)))
    }

    pub(crate) fn show_variables(&mut self, wanted: bool, cx: &mut Context<Self>) {
        self.as_variables = wanted;
        self.comparison = None;
        self.cells.clear();
        self.previous_cells.clear();
        self.read(cx);
        cx.notify();
    }

    /// Follows after the bytes, which tell the address.
    pub(super) fn read_variables(&mut self, memory: &Memory, cx: &mut Context<Self>) {
        self.reading = true;
        let request = DescribeMemory {
            address: format!("{:#010x}", memory.address),
            length: memory.data.len() as u32,
            format: Format::Automatic,
        };
        ask(
            &self.session,
            request,
            |this: &mut Self, result, cx| {
                this.reading = false;
                match result {
                    Ok(cells) => this.cells = cells,
                    Err(failure) => this.problem = Some(failure.message),
                }
                if std::mem::take(&mut this.outdated) {
                    this.read(cx);
                }
                cx.notify();
            },
            cx,
        );
    }

    fn assign(&mut self, cell: &Cell, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let expression = cell.name.clone();
        dialogs::ask_value(
            format!("Value of {}", cell.name),
            "Write",
            &cell.text,
            move |text, _, cx| {
                let request = Assign {
                    expression: expression.clone(),
                    value: text.to_owned(),
                    frame: 0,
                };
                view.update(cx, |this, cx| {
                    ask(
                        &this.session,
                        request,
                        |this: &mut Self, result, cx| {
                            if let Err(failure) = result {
                                this.tell(&failure.message, cx);
                            }
                            this.read(cx);
                        },
                        cx,
                    );
                })
                .ok();
                Ok(())
            },
            window,
            cx,
        );
    }

    fn changed(&self, cell: &Cell) -> bool {
        let same = |old: &&Cell| old.name == cell.name && old.address == cell.address;
        let old = self.previous_cells.iter().find(same);
        old.is_some_and(|old| old.text != cell.text)
    }

    pub(super) fn variables(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let hover = cx.theme().secondary_hover;
        let rows = self.cells.iter().enumerate().map(|(index, cell)| {
            let named = !cell.name.is_empty();
            let name = if named { &cell.name } else { "no variable" };
            let row = h_flex()
                .id(("cell", index))
                .h(px(21.))
                .flex_none()
                .px_4()
                .gap_5()
                .when(!named, |row| row.text_color(muted))
                .child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .child(format!("{:08X}", cell.address)),
                )
                .child(
                    div()
                        .w(px(260.))
                        .flex_none()
                        .truncate()
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .w(px(260.))
                        .flex_none()
                        .truncate()
                        .when(self.changed(cell), |text| text.text_color(warning))
                        .child(cell.text.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(muted)
                        .child(cell.type_name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .child(size_text(cell.size)),
                );
            if !named {
                return row;
            }
            let cell = cell.clone();
            row.cursor_pointer()
                .hover(|row| row.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| this.assign(&cell, window, cx)))
        });
        let rows: Vec<_> = rows.collect();
        v_flex().pb_2().children(rows)
    }
}
