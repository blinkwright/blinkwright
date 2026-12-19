//! Registers of the chip's peripherals, with the names of the manufacturer.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use api::{
    DescribePeripheral, ListPeripherals, PeripheralEntry, PeripheralField, PeripheralRegister,
    ReadPeripheral, State, WritePeripheral,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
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
};
use crate::dialogs;

/// How often visible registers are read while the program runs.
const REFRESH: Duration = Duration::from_millis(250);
const ROW_HEIGHT: f32 = 24.;

pub struct PeripheralsView {
    session: Entity<Session>,
    search: Entity<InputState>,
    /// Empty until somebody looks.
    list: Vec<PeripheralEntry>,
    chosen: Option<String>,
    registers: Vec<PeripheralRegister>,
    values: HashMap<String, u32>,
    /// Values before the last change of the program.
    previous: HashMap<String, u32>,
    opened: HashSet<String>,
    problem: Option<String>,
    visible: bool,
    reading: bool,
    /// The program changed while registers were read.
    outdated: bool,
    was_running: bool,
    refresh: Task<()>,
}

/// A line of the table: a register, or one of its fields.
#[derive(Clone, Copy)]
enum Row {
    Register(usize),
    Field(usize, usize),
}

impl PeripheralsView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(first) = this.found(cx).first().map(|entry| entry.name.clone())
            {
                this.show(&first, cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&session, |this, _, event, cx| {
            if matches!(event, super::SessionEvent::Place) {
                this.program_changed(cx);
            }
        })
        .detach();
        Self {
            session,
            search,
            list: Vec::new(),
            chosen: None,
            registers: Vec::new(),
            values: HashMap::new(),
            previous: HashMap::new(),
            opened: HashSet::new(),
            problem: None,
            visible: false,
            reading: false,
            outdated: false,
            was_running: false,
            refresh: Task::ready(()),
        }
    }

    /// Hidden registers are not read.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible && self.list.is_empty() {
            self.load(cx);
        }
        self.program_changed(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        ask(
            &self.session,
            ListPeripherals {},
            |this, result, cx| {
                match result {
                    Ok(list) => {
                        this.list = list;
                        this.problem = None;
                    }
                    Err(failure) => this.problem = Some(failure.message),
                }
                cx.notify();
            },
            cx,
        );
    }

    pub fn show(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.chosen.as_deref() == Some(name) {
            return;
        }
        self.chosen = Some(name.to_owned());
        self.registers.clear();
        self.values.clear();
        self.previous.clear();
        self.opened.clear();
        let name = name.to_owned();
        ask(
            &self.session,
            DescribePeripheral { name: name.clone() },
            move |this, result, cx| {
                if this.chosen.as_deref() != Some(&name) {
                    return;
                }
                match result {
                    Ok(registers) => {
                        this.registers = registers;
                        this.problem = None;
                    }
                    Err(failure) => this.problem = Some(failure.message),
                }
                this.read(cx);
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn program_changed(&mut self, cx: &mut Context<Self>) {
        let state = self.session.read(cx).state().clone();
        // After a run, the values from before the run are the ones to compare.
        if !self.was_running {
            self.previous = self.values.clone();
        }
        self.was_running = state == State::Running;
        self.refresh = Task::ready(());
        if !state.is_connected() {
            self.values.clear();
            if state == State::Disconnected {
                // The chip can have been changed in the settings.
                self.list.clear();
                if self.visible {
                    self.load(cx);
                }
            }
            cx.notify();
            return;
        }
        self.read(cx);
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

    fn read(&mut self, cx: &mut Context<Self>) {
        let connected = self.session.read(cx).state().is_connected();
        let Some(name) = self.chosen.clone().filter(|_| self.visible && connected) else {
            return;
        };
        // A slow probe must not collect requests.
        if self.reading {
            self.outdated = true;
            return;
        }
        self.reading = true;
        ask(
            &self.session,
            ReadPeripheral { path: name.clone() },
            move |this, result, cx| {
                this.reading = false;
                let current = this.chosen.as_deref() == Some(&name);
                if std::mem::take(&mut this.outdated) || !current {
                    this.read(cx);
                }
                if !current {
                    return;
                }
                match result {
                    Ok(values) => {
                        let values = values.into_iter();
                        // A value that was read by hand stays.
                        let values = values.filter_map(|v| Some((v.name, v.value?)));
                        this.values.extend(values);
                        this.problem = None;
                    }
                    Err(failure) => {
                        this.values.clear();
                        this.problem = Some(failure.message);
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Reads a register that changes by it, because the user wants it.
    fn read_one(&mut self, register: String, cx: &mut Context<Self>) {
        let Some(name) = self.chosen.clone() else {
            return;
        };
        ask(
            &self.session,
            ReadPeripheral {
                path: format!("{name}.{register}"),
            },
            move |this, result, cx| {
                if this.chosen.as_deref() != Some(&name) {
                    return;
                }
                match result {
                    Ok(values) => {
                        let values = values.into_iter();
                        let values = values.filter_map(|v| Some((v.name, v.value?)));
                        this.values.extend(values);
                    }
                    Err(failure) => this.problem = Some(failure.message),
                }
                cx.notify();
            },
            cx,
        );
    }

    pub fn toggle(&mut self, register: &str, cx: &mut Context<Self>) {
        if !self.opened.remove(register) {
            self.opened.insert(register.to_owned());
        }
        cx.notify();
    }

    /// Asks for a new value of `TIM2.ARR` or `TIM2.CR1.CEN`.
    fn change(
        &mut self,
        path: String,
        old: String,
        hint: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = if hint.is_empty() {
            path.clone()
        } else {
            format!("{path}: {hint}")
        };
        let view = cx.weak_entity();
        dialogs::ask_value(
            title,
            "Write",
            &old,
            move |text, _, cx| {
                let value = text.trim().to_owned();
                if value.is_empty() {
                    return Err("Write a number, for example 0x1F or 0b101.".into());
                }
                let path = path.clone();
                view.update(cx, |this, cx| {
                    ask(
                        &this.session,
                        WritePeripheral { path, value },
                        |this, result, cx| {
                            this.read(cx);
                            if let Err(failure) = result {
                                // Values stay visible, so it needs its own place.
                                let message = failure.message;
                                this.session.update(cx, |_, cx| {
                                    cx.emit(super::SessionEvent::Failed(message));
                                });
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

    fn found(&self, cx: &App) -> Vec<&PeripheralEntry> {
        let typed = self.search.read(cx).value().trim().to_lowercase();
        let fits = |text: &str| text.to_lowercase().contains(&typed);
        let mut found: Vec<_> = self
            .list
            .iter()
            .filter(|entry| fits(&entry.name) || fits(&entry.description))
            .collect();
        // Names count more than descriptions.
        found.sort_by_key(|entry| !fits(&entry.name));
        found
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (index, register) in self.registers.iter().enumerate() {
            rows.push(Row::Register(index));
            if self.opened.contains(&register.name) {
                rows.extend((0..register.fields.len()).map(|field| Row::Field(index, field)));
            }
        }
        rows
    }

    fn peripheral_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let names: Vec<_> = self
            .found(cx)
            .into_iter()
            .map(|entry| entry.name.clone())
            .collect();
        let theme = cx.theme();
        let (active, hover) = (theme.list_active, theme.list_hover);
        let items = names.into_iter().enumerate().map(|(index, name)| {
            let chosen = self.chosen.as_deref() == Some(&name);
            div()
                .id(index)
                .h(px(ROW_HEIGHT))
                .flex_none()
                .px_3()
                .flex()
                .items_center()
                .cursor_pointer()
                .when(chosen, |item| item.bg(active))
                .when(!chosen, |item| item.hover(|item| item.bg(hover)))
                .child(name.clone())
                .on_click(cx.listener(move |this, _, _, cx| this.show(&name, cx)))
        });
        let items: Vec<_> = items.collect();
        v_flex()
            .w(px(190.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .px_3()
                    .pb_2()
                    .child(Input::new(&self.search).small().cleanable(true)),
            )
            .child(
                div()
                    .id("peripherals")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .font_family(mono(cx))
                    .text_size(px(12.5))
                    .child(v_flex().children(items)),
            )
    }

    fn row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        match row {
            Row::Register(index) => self.register_row(index, cx),
            Row::Field(register, field) => self.field_row(register, field, cx),
        }
    }

    fn line(&self, id: ElementId, inner: bool) -> Stateful<Div> {
        h_flex()
            .id(id)
            .h(px(ROW_HEIGHT))
            .px_3()
            .gap_2()
            .when(inner, |line| line.pl(px(34.)))
    }

    /// The text of a value. A click changes it.
    fn value(&self, id: ElementId, text: String, changed: bool, cx: &App) -> Stateful<Div> {
        let warning = cx.theme().warning;
        div()
            .id(id)
            .px_1()
            .rounded(px(3.))
            .truncate()
            .when(changed, |value| value.text_color(warning))
            .child(text)
    }

    fn register_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(register) = self.registers.get(index) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.secondary_hover);
        let value = self.values.get(&register.name).copied();
        let before = self.previous.get(&register.name).copied();
        let halted = self.session.read(cx).state().is_halted();
        let changed = halted && before.is_some() && value != before;
        let connected = self.session.read(cx).state().is_connected();
        let text = shown(register, value, connected);
        let name = register.name.clone();
        let opens = !register.fields.is_empty();
        let opened = self.opened.contains(&name);
        let mut shown = self.value(("register-value", index).into(), text, changed, cx);
        if value.is_none() {
            shown = shown.text_color(muted);
        }
        if register.writable && connected {
            let path = format!("{}.{name}", self.chosen.as_deref().unwrap_or_default());
            let old = value.map(|value| format!("{value:#x}")).unwrap_or_default();
            shown = shown
                .cursor_pointer()
                .hover(|value| value.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.change(path.clone(), old.clone(), String::new(), window, cx);
                }));
        }
        let icon = if opened {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        let offers_reading = register.changes_when_read && register.readable && connected;
        let to_read = name.clone();
        self.line(("register", index).into(), false)
            .hover(|line| line.bg(hover.opacity(0.5)))
            .when(opens, |line| {
                let name = name.clone();
                line.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(&name, cx)))
            })
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .text_color(muted)
                    .when(opens, |place| {
                        place.child(gpui_kit::component::Icon::new(icon).xsmall())
                    }),
            )
            .child(div().w(px(150.)).flex_none().truncate().child(name))
            .child(h_flex().w(px(190.)).flex_none().gap_1().child(shown).when(
                offers_reading,
                |place| {
                    place.child(
                        Button::new(("read", index))
                            .ghost()
                            .xsmall()
                            .label("Read")
                            .tooltip("Reading it takes the data away from the program")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.read_one(to_read.clone(), cx);
                            })),
                    )
                },
            ))
            .child(description(&register.description, cx))
            .into_any_element()
    }

    fn field_row(&self, index: usize, place: usize, cx: &mut Context<Self>) -> AnyElement {
        let register = self.registers.get(index);
        let Some((register, field)) = register.and_then(|r| Some((r, r.fields.get(place)?))) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.secondary_hover);
        let value = self.values.get(&register.name).map(|v| field.value(*v));
        let before = self.previous.get(&register.name).map(|v| field.value(*v));
        let halted = self.session.read(cx).state().is_halted();
        let changed = halted && before.is_some() && value != before;
        let text = value.map_or("–".into(), |value| field_text(field, value));
        let id = index * 64 + place;
        let mut shown = self.value(("field-value", id).into(), text, changed, cx);
        if field.writable && self.session.read(cx).state().is_connected() {
            let peripheral = self.chosen.as_deref().unwrap_or_default();
            let path = format!("{peripheral}.{}.{}", register.name, field.name);
            let old = value.map(|value| format!("{value:#x}")).unwrap_or_default();
            let names = field.choices.iter().map(|choice| choice.name.as_str());
            let hint = names.collect::<Vec<_>>().join(", ");
            shown = shown
                .cursor_pointer()
                .hover(|value| value.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(path.clone(), old.clone(), hint.clone(), window, cx);
                }));
        }
        self.line(("field", id).into(), true)
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .text_color(muted)
                    .child(bits(field)),
            )
            .child(
                div()
                    .w(px(98.))
                    .flex_none()
                    .truncate()
                    .child(field.name.clone()),
            )
            .child(h_flex().w(px(190.)).flex_none().child(shown))
            .child(description(&field.description, cx))
            .into_any_element()
    }
}

fn description(text: &str, cx: &App) -> impl IntoElement + use<> {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .font_family(cx.theme().font_family.clone())
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}

fn shown(register: &PeripheralRegister, value: Option<u32>, connected: bool) -> String {
    let digits = register.size.div_ceil(4) as usize;
    match value {
        Some(value) => format!("0x{value:0digits$X}"),
        None if !register.readable => "write only".into(),
        None if !connected => "–".into(),
        None if register.changes_when_read => "not read".into(),
        None => "–".into(),
    }
}

fn field_text(field: &PeripheralField, value: u32) -> String {
    match field.choice(value) {
        Some(choice) => format!("{value:#X} {}", choice.name),
        None if field.width == 1 => value.to_string(),
        None => format!("0x{value:X}"),
    }
}

/// `4`, or `7:4`.
fn bits(field: &PeripheralField) -> String {
    match field.width {
        0 | 1 => field.offset.to_string(),
        width => format!("{}:{}", field.offset + width - 1, field.offset),
    }
}

impl Render for PeripheralsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = |text: SharedString| {
            div()
                .px_4()
                .text_size(px(12.5))
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element()
        };
        if self.list.is_empty() {
            let text = self.problem.clone();
            return note(text.unwrap_or_else(|| "Reading…".into()).into());
        }
        let content = match (&self.problem, &self.chosen) {
            (Some(problem), _) => note(problem.clone().into()),
            (None, None) => note("Choose a peripheral to see its registers.".into()),
            (None, Some(_)) => {
                let rows = self.rows();
                uniform_list(
                    "registers",
                    rows.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|index| Some(this.row(*rows.get(index)?, cx)))
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .font_family(mono(cx))
                .text_size(px(12.5))
                .into_any_element()
            }
        };
        h_flex()
            .size_full()
            .items_start()
            .child(self.peripheral_list(cx))
            .child(div().flex_1().h_full().min_w_0().child(content))
            .into_any_element()
    }
}

#[cfg(test)]
impl PeripheralsView {
    pub fn read_values(&self) -> &HashMap<String, u32> {
        &self.values
    }
}

#[cfg(test)]
mod tests {
    use api::{FieldChoice, PeripheralField};

    use super::{bits, field_text};

    #[test]
    fn fields_show_bits_and_names() {
        let mut field = PeripheralField {
            name: "MODE".into(),
            description: String::new(),
            offset: 4,
            width: 2,
            writable: true,
            choices: vec![FieldChoice {
                value: 2,
                name: "Alternate".into(),
                description: String::new(),
            }],
        };
        assert_eq!(bits(&field), "5:4");
        assert_eq!(field_text(&field, 2), "0x2 Alternate");
        assert_eq!(field_text(&field, 3), "0x3");
        field.width = 1;
        assert_eq!(
            (bits(&field), field_text(&field, 1)),
            ("4".into(), "1".into())
        );
    }
}
