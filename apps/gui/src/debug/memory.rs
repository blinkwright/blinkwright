//! Memory of the chip: RAM, flash and the registers of peripherals.

use std::time::Duration;

use api::{Cell, Comparison, Memory, ReadMemory, WriteMemory};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    mono,
    session::{Session, ask},
    text_note,
};
use crate::dialogs;

const ROW: usize = 16;
const PAGE: u32 = 256;
/// Keep the context around a match inside the same 4 KiB region. The previous
/// or next region may be outside the chip's RAM or flash.
pub(super) fn page_for_match(address: u32) -> u32 {
    let region = address & !0xfff;
    let row = address & !(ROW as u32 - 1);
    row.saturating_sub(2 * ROW as u32)
        .clamp(region, region + (4096 - PAGE))
}

/// How often visible memory is read while the program runs.
const REFRESH: Duration = Duration::from_millis(250);
/// Addresses that every Cortex-M chip has, and the stack.
const PLACES: [(&str, &str); 4] = [
    ("RAM", "0x20000000"),
    ("Flash", "0x08000000"),
    ("Stack", "$sp"),
    ("Peripherals", "0x40000000"),
];

pub struct MemoryView {
    /// Its messages belong there, also if another window is in front.
    pub(super) window: AnyWindowHandle,
    pub(super) session: Entity<Session>,
    input: Entity<InputState>,
    /// What the user wants to see, as a number or an expression.
    pub(super) wanted: String,
    pub(crate) memory: Option<Memory>,
    /// The same bytes before the last change of the program.
    previous: Option<Memory>,
    /// Shows the variables in this memory instead of its bytes.
    pub(super) as_variables: bool,
    pub(crate) cells: Vec<Cell>,
    pub(super) previous_cells: Vec<Cell>,
    pub(super) problem: Option<String>,
    visible: bool,
    pub(super) reading: bool,
    /// The program changed while memory was read.
    pub(super) outdated: bool,
    was_running: bool,
    refresh: Task<()>,
    /// What the user searched last, and where it was found with which length.
    pub(super) searched: String,
    pub(crate) found: Option<(u32, usize)>,
    /// Shown in place of the bytes.
    pub(crate) comparison: Option<Comparison>,
}

impl MemoryView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wanted = PLACES[0].1.to_owned();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Address or variable")
                .default_value(wanted.clone())
        });
        cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let wanted = input.read(cx).value().trim().to_owned();
                this.show(wanted, cx);
            }
        })
        .detach();
        cx.subscribe(&session, |this, _, event, cx| {
            if matches!(event, super::SessionEvent::Place) {
                this.program_changed(cx);
            }
        })
        .detach();
        Self {
            window: window.window_handle(),
            session,
            input,
            wanted,
            memory: None,
            previous: None,
            as_variables: false,
            cells: Vec::new(),
            previous_cells: Vec::new(),
            problem: None,
            visible: false,
            reading: false,
            outdated: false,
            was_running: false,
            refresh: Task::ready(()),
            searched: String::new(),
            found: None,
            comparison: None,
        }
    }

    /// Hidden memory is not read.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.program_changed(cx);
        }
    }

    fn program_changed(&mut self, cx: &mut Context<Self>) {
        let state = self.session.read(cx).state().clone();
        // After a run, the bytes from before the run are the ones to compare.
        if !self.was_running {
            self.previous = self.memory.clone();
            self.previous_cells = self.cells.clone();
        }
        self.was_running = state == api::State::Running;
        if !state.is_connected() {
            self.memory = None;
            self.cells.clear();
            self.comparison = None;
            self.found = None;
            self.refresh = Task::ready(());
            return;
        }
        self.read(cx);
        self.refresh = Task::ready(());
        if self.visible && !state.is_halted() {
            self.refresh = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(REFRESH).await;
                    if this.update(cx, |this, cx| this.read(cx)).is_err() {
                        break;
                    }
                }
            });
        }
    }

    pub(crate) fn show(&mut self, wanted: String, cx: &mut Context<Self>) {
        self.wanted = wanted;
        self.previous = None;
        self.previous_cells.clear();
        self.read(cx);
    }

    pub(super) fn read(&mut self, cx: &mut Context<Self>) {
        // A slow probe must not collect requests.
        if !self.visible || !self.session.read(cx).state().is_connected() {
            return;
        }
        if self.reading {
            self.outdated = true;
            return;
        }
        self.reading = true;
        let request = ReadMemory {
            address: self.wanted.clone(),
            length: PAGE,
        };
        let wanted = self.wanted.clone();
        ask(
            &self.session,
            request,
            move |this, result, cx| {
                this.reading = false;
                let outdated = std::mem::take(&mut this.outdated);
                if outdated || wanted != this.wanted {
                    this.read(cx);
                }
                if wanted != this.wanted {
                    return;
                }
                match result {
                    Ok(memory) => {
                        this.problem = None;
                        if this.as_variables && !this.reading {
                            this.read_variables(&memory, cx);
                        }
                        this.memory = Some(memory);
                    }
                    Err(failure) => {
                        this.memory = None;
                        this.problem = Some(failure.message);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(super) fn go_to(&mut self, wanted: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(wanted.clone(), window, cx);
        });
        self.comparison = None;
        self.show(wanted, cx);
    }

    /// The same for an answer of the engine, which has no window.
    pub(super) fn show_later(&mut self, wanted: String, cx: &mut Context<Self>) {
        let (input, text, window) = (self.input.clone(), wanted.clone(), self.window);
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                })
                .ok();
        });
        self.show(wanted, cx);
    }

    fn turn(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(memory) = &self.memory {
            let address = if forward {
                memory.address.saturating_add(PAGE)
            } else {
                memory.address.saturating_sub(PAGE)
            };
            self.go_to(format!("{address:#010x}"), window, cx);
        }
    }

    fn change(&mut self, address: u32, old: u8, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        dialogs::ask_value(
            format!("Byte at {address:#010x}"),
            "Write",
            &format!("{old:02X}"),
            move |text, _, cx| {
                let text = text.trim_start_matches("0x").replace(' ', "");
                let data = api::hex::decode(&text)
                    .filter(|data| !data.is_empty())
                    .ok_or("Write hexadecimal bytes, for example 3F or 01 A0.")?;
                let request = WriteMemory {
                    address: format!("{address:#x}"),
                    data,
                };
                view.update(cx, |this, cx| {
                    ask(
                        &this.session,
                        request,
                        |this, result, cx| {
                            this.read(cx);
                            if let Err(failure) = result {
                                this.problem = Some(failure.message);
                            }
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

    fn bar(&self, connected: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let turn = |id, icon, forward, name: &'static str, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(name)
                .disabled(self.memory.is_none())
                .on_click(cx.listener(move |this, _, window, cx| this.turn(forward, window, cx)))
        };
        // In a narrow window, the tools come below the address.
        h_flex()
            .flex_none()
            .flex_wrap()
            .px_4()
            .pb_2()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "memory-address".into())
                    .flex_none()
                    .w(px(220.))
                    .child(Input::new(&self.input).small().font_family(mono(cx))),
            )
            .child(turn("back", IconName::ChevronLeft, false, "Earlier", cx))
            .child(turn("forward", IconName::ChevronRight, true, "Later", cx))
            .child(div().w(px(8.)))
            .children(PLACES.map(|(name, address)| {
                Button::new(name)
                    .ghost()
                    .small()
                    .label(name)
                    .disabled(!connected)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to(address.into(), window, cx);
                    }))
            }))
            .child(div().flex_1())
            .child(self.kind_of_view(cx))
            .child(self.tools(connected, cx))
    }

    fn bytes(&self, memory: &Memory, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let previous = self
            .previous
            .as_ref()
            .filter(|p| p.address == memory.address);
        let changed = |index: usize| {
            previous.is_some_and(|previous| previous.data.get(index) != memory.data.get(index))
        };
        let found = self.found;
        let is_found = |address: u32| {
            found.is_some_and(|(start, length)| {
                let distance = address.wrapping_sub(start) as usize;
                distance < length
            })
        };
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let selection = cx.theme().selection;
        let hover = cx.theme().secondary_hover;
        let rows = memory.data.chunks(ROW).enumerate().map(|(row, bytes)| {
            let text: String = bytes.iter().map(|byte| letter(*byte)).collect();
            let start = row * ROW;
            let cells = bytes.iter().enumerate().map(|(column, &byte)| {
                let index = start + column;
                let address = memory.address.wrapping_add(index as u32);
                div()
                    .id(index)
                    .px(px(3.5))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .hover(|cell| cell.bg(hover))
                    .when(column % 8 == 0 && column > 0, |cell| cell.ml_2())
                    .when(is_found(address), |cell| cell.bg(selection))
                    .when(changed(index), |cell| cell.text_color(warning))
                    .child(format!("{byte:02X}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change(address, byte, window, cx);
                    }))
            });
            let cells: Vec<_> = cells.collect();
            h_flex()
                .h(px(21.))
                .flex_none()
                .gap_5()
                .child(
                    div()
                        .text_color(muted)
                        .child(format!("{:08X}", memory.address.wrapping_add(start as u32))),
                )
                .child(h_flex().children(cells))
                .child(div().text_color(muted).child(text))
        });
        let rows: Vec<_> = rows.collect();
        v_flex().px_4().pb_2().children(rows)
    }
}

fn letter(byte: u8) -> char {
    if byte == b' ' || byte.is_ascii_graphic() {
        byte as char
    } else {
        '.'
    }
}

impl Render for MemoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.session.read(cx).state().is_connected();
        let content = match (&self.memory, &self.problem) {
            (_, _) if !connected => text_note("Memory is visible while a chip is connected.", cx),
            (_, Some(problem)) => text_note(problem.clone(), cx),
            _ if self.comparison.is_some() => {
                let result = self.comparison.clone().unwrap_or_default();
                self.differences(&result, cx).into_any_element()
            }
            (Some(_), None) if self.as_variables => self.variables(cx).into_any_element(),
            (Some(memory), None) => {
                let memory = memory.clone();
                self.bytes(&memory, cx).into_any_element()
            }
            (None, None) => super::busy_note(cx),
        };
        v_flex().size_full().child(self.bar(connected, cx)).child(
            div()
                .id("memory")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .font_family(mono(cx))
                .text_size(px(12.5))
                .child(content),
        )
    }
}
