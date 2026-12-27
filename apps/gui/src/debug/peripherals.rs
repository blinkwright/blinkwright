//! Registers of the chip's peripherals, with the names of the manufacturer.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use api::{
    DescribePeripheral, Failure, FindRegisters, ListPeripherals, PeripheralEntry, PeripheralField,
    PeripheralRegister, PeripheralValue, ReadPeripheral, RegisterEntry, State, WritePeripheral,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use project::RegisterGroup;

use super::{
    mono,
    session::{Session, ask},
    text_note,
};
use crate::{
    dialogs,
    question::{Answer, Question, Tone},
};

/// How often visible registers are read while the program runs.
const REFRESH: Duration = Duration::from_millis(250);
const ROW_HEIGHT: f32 = 24.;

#[derive(Clone, Debug, PartialEq)]
enum Chosen {
    Peripheral(String),
    /// Registers that the user has put together.
    Group(String),
}

/// A register in the table.
struct Entry {
    /// For example `TIM2.CR1`.
    path: String,
    register: PeripheralRegister,
    /// Another chip can lack a register of a group.
    known: bool,
}

impl Entry {
    /// Whether it can be read again and again.
    fn is_harmless(&self) -> bool {
        self.known && self.register.readable && !self.register.changes_when_read
    }
}

pub struct PeripheralsView {
    session: Entity<Session>,
    search: Entity<InputState>,
    /// Empty until somebody looks.
    list: Vec<PeripheralEntry>,
    /// Registers that fit the search, for example `TIM2.CR1`.
    found: Vec<RegisterEntry>,
    chosen: Option<Chosen>,
    /// Counts the choices, to know late answers.
    choice: usize,
    registers: Vec<Entry>,
    /// All values belong to a path such as `TIM2.CR1`.
    values: HashMap<String, u32>,
    /// Values before the last change of the program.
    previous: HashMap<String, u32>,
    opened: HashSet<String>,
    /// The register that the user searched.
    marked: Option<String>,
    scroll: UniformListScrollHandle,
    problem: Option<String>,
    visible: bool,
    /// Requests without an answer yet.
    reading: usize,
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
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Peripheral or register"));
        cx.subscribe(&search, |this, _, event, cx| {
            match event {
                InputEvent::Change => this.find(cx),
                InputEvent::PressEnter { .. } => this.show_first(cx),
                _ => {}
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
        let project = session.read(cx).project().clone();
        cx.observe(&project, |this, _, cx| this.groups_changed(cx))
            .detach();
        Self {
            session,
            search,
            list: Vec::new(),
            found: Vec::new(),
            chosen: None,
            choice: 0,
            registers: Vec::new(),
            values: HashMap::new(),
            previous: HashMap::new(),
            opened: HashSet::new(),
            marked: None,
            scroll: UniformListScrollHandle::new(),
            problem: None,
            visible: false,
            reading: 0,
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

    fn typed(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    /// Looks for registers. One letter would find nearly all.
    fn find(&mut self, cx: &mut Context<Self>) {
        let text = self.typed(cx);
        if text.len() < 2 {
            self.found.clear();
            return;
        }
        ask(
            &self.session,
            FindRegisters { text: text.clone() },
            move |this, result, cx| {
                if this.typed(cx) == text {
                    this.found = result.unwrap_or_default();
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn show_first(&mut self, cx: &mut Context<Self>) {
        let first = self.matching(cx).first().map(|entry| entry.name.clone());
        if let Some(name) = first {
            self.show(&name, cx);
        } else if let Some(register) = self.found.first() {
            let path = register.path.clone();
            self.show_register(&path, cx);
        }
    }

    pub fn show(&mut self, name: &str, cx: &mut Context<Self>) {
        self.choose(Chosen::Peripheral(name.to_owned()), cx);
    }

    /// Shows `TIM2.CR1` among the registers of TIM2.
    pub fn show_register(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some((peripheral, _)) = path.split_once('.') else {
            return;
        };
        self.show(peripheral, cx);
        self.marked = Some(path.to_owned());
        self.opened.insert(path.to_owned());
        self.scroll_to_marked();
        cx.notify();
    }

    #[cfg(feature = "measure")]
    pub fn scroll_to(&self, row: usize) {
        self.scroll.scroll_to_item_strict(row, ScrollStrategy::Top);
    }

    fn scroll_to_marked(&self) {
        let rows = self.rows();
        let place = rows.iter().position(|row| match row {
            Row::Register(index) => Some(&self.registers[*index].path) == self.marked.as_ref(),
            Row::Field(..) => false,
        });
        if let Some(place) = place {
            self.scroll.scroll_to_item(place, ScrollStrategy::Top);
        }
    }

    fn choose(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        self.marked = None;
        if self.chosen.as_ref() == Some(&chosen) {
            cx.notify();
            return;
        }
        self.chosen = Some(chosen);
        self.registers.clear();
        self.values.clear();
        self.previous.clear();
        self.opened.clear();
        self.describe(cx);
        cx.notify();
    }

    fn groups(&self, cx: &App) -> Vec<RegisterGroup> {
        let project = self.session.read(cx).project().read(cx);
        project.get().debug.groups.clone()
    }

    /// The registers of the chosen group.
    fn members(&self, cx: &App) -> Option<Vec<String>> {
        let Some(Chosen::Group(name)) = &self.chosen else {
            return None;
        };
        let mut groups = self.groups(cx).into_iter();
        Some(groups.find(|group| group.name == *name)?.registers)
    }

    /// Here, or in the project file.
    fn groups_changed(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.chosen, Some(Chosen::Group(_))) {
            cx.notify();
            return;
        }
        match self.members(cx) {
            None => {
                self.chosen = None;
                self.registers.clear();
            }
            Some(members) => {
                let shown = self.registers.iter().map(|entry| &entry.path);
                if !shown.eq(members.iter()) {
                    self.describe(cx);
                }
            }
        }
        cx.notify();
    }

    /// Asks what the registers are, and then for their values.
    fn describe(&mut self, cx: &mut Context<Self>) {
        self.choice += 1;
        self.reading = 0;
        self.problem = None;
        let choice = self.choice;
        let members = self.members(cx);
        let mut peripherals: Vec<String> = match (&self.chosen, &members) {
            (Some(Chosen::Peripheral(name)), _) => vec![name.clone()],
            (_, Some(members)) => {
                let names = members.iter().filter_map(|path| path.split_once('.'));
                names.map(|(name, _)| name.to_owned()).collect()
            }
            _ => Vec::new(),
        };
        peripherals.sort();
        peripherals.dedup();
        if peripherals.is_empty() {
            self.registers.clear();
            return;
        }
        let missing = Rc::new(Cell::new(peripherals.len()));
        let known = Rc::new(RefCell::new(HashMap::new()));
        for name in peripherals {
            let (missing, known, members) = (missing.clone(), known.clone(), members.clone());
            ask(
                &self.session,
                DescribePeripheral { name: name.clone() },
                move |this, result, cx| {
                    if this.choice != choice {
                        return;
                    }
                    missing.set(missing.get() - 1);
                    match result {
                        Ok(registers) => {
                            let entries = registers.into_iter().map(|register| {
                                let path = format!("{name}.{}", register.name);
                                Entry {
                                    path,
                                    register,
                                    known: true,
                                }
                            });
                            match &members {
                                None => this.registers = entries.collect(),
                                Some(_) => known
                                    .borrow_mut()
                                    .extend(entries.map(|entry| (entry.path.clone(), entry))),
                            }
                        }
                        Err(failure) if members.is_none() => {
                            this.problem = Some(failure.message);
                        }
                        Err(_) => {}
                    }
                    if missing.get() > 0 {
                        return;
                    }
                    if let Some(members) = members {
                        let mut known = known.borrow_mut();
                        let entry =
                            |path: String| known.remove(&path).unwrap_or_else(|| unknown(path));
                        this.registers = members.into_iter().map(entry).collect();
                    }
                    this.scroll_to_marked();
                    this.read(cx);
                    cx.notify();
                },
                cx,
            );
        }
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
        if !self.visible || !connected {
            return;
        }
        // A slow probe must not collect requests.
        if self.reading > 0 {
            self.outdated = true;
            return;
        }
        let paths = match &self.chosen {
            None => return,
            Some(Chosen::Peripheral(name)) => vec![name.clone()],
            Some(Chosen::Group(_)) => {
                let harmless = self.registers.iter().filter(|entry| entry.is_harmless());
                harmless.map(|entry| entry.path.clone()).collect()
            }
        };
        self.reading = paths.len();
        for path in paths {
            self.request(path, true, cx);
        }
    }

    /// Reads a register that changes by it, because the user wants it.
    fn read_one(&mut self, path: String, cx: &mut Context<Self>) {
        self.request(path, false, cx);
    }

    fn request(&mut self, path: String, counted: bool, cx: &mut Context<Self>) {
        let choice = self.choice;
        let request = ReadPeripheral { path: path.clone() };
        let answer = move |this: &mut Self,
                           result: Result<Vec<PeripheralValue>, Failure>,
                           cx: &mut Context<Self>| {
            if this.choice != choice {
                return;
            }
            if counted {
                this.reading = this.reading.saturating_sub(1);
            }
            let peripheral = path.split('.').next().unwrap_or_default();
            match result {
                Ok(values) => {
                    // A value that was read by hand stays.
                    let values = values.into_iter();
                    let values =
                        values.filter_map(|v| Some((format!("{peripheral}.{}", v.name), v.value?)));
                    this.values.extend(values);
                    this.problem = None;
                }
                // One register must not hide the rest of its group.
                Err(_) if matches!(this.chosen, Some(Chosen::Group(_))) => {
                    this.values.remove(&path);
                }
                Err(failure) => {
                    this.values.clear();
                    this.problem = Some(failure.message);
                }
            }
            if this.reading == 0 && std::mem::take(&mut this.outdated) {
                this.read(cx);
            }
            cx.notify();
        };
        ask(&self.session, request, answer, cx);
    }

    pub(crate) fn change_groups(
        &self,
        change: impl FnOnce(&mut Vec<RegisterGroup>),
        cx: &mut Context<Self>,
    ) {
        let project = self.session.read(cx).project().clone();
        project.update(cx, |project, cx| {
            project.change(|project| change(&mut project.debug.groups), cx);
        });
    }

    /// Puts a register into a group, or takes it out.
    pub fn toggle_member(&mut self, group: &str, path: &str, cx: &mut Context<Self>) {
        self.change_groups(
            |groups| {
                let Some(group) = groups.iter_mut().find(|one| one.name == group) else {
                    return;
                };
                if group.registers.iter().any(|member| member == path) {
                    group.registers.retain(|member| member != path);
                } else {
                    group.registers.push(path.to_owned());
                }
            },
            cx,
        );
    }

    pub fn add_group(&mut self, name: &str, first: Option<String>, cx: &mut Context<Self>) {
        let group = RegisterGroup {
            name: name.to_owned(),
            registers: first.into_iter().collect(),
        };
        self.change_groups(|groups| groups.push(group), cx);
    }

    /// Asks for the name of a new group, or for another name of an old one.
    fn name_group(
        &mut self,
        old: Option<String>,
        first: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, button) = match &old {
            Some(_) => ("Rename the group", "Rename"),
            None => ("New group of registers", "Create"),
        };
        let view = cx.weak_entity();
        dialogs::ask_value(
            title,
            button,
            &old.clone().unwrap_or_default(),
            move |text, _, cx| {
                let name = text.trim().to_owned();
                let (old, first) = (old.clone(), first.clone());
                let result = view.update(cx, |this, cx| {
                    if name.is_empty() {
                        return Err("Write a name, for example Motor.".to_owned());
                    }
                    let mut others = this.groups(cx).into_iter();
                    if others.any(|one| one.name == name && Some(&one.name) != old.as_ref()) {
                        return Err(format!(
                            "There is already a group {name}. Use another name."
                        ));
                    }
                    match old {
                        Some(old) => this.rename_group(&old, &name, cx),
                        None => {
                            // With a register, the user stays with its peripheral.
                            let shows = first.is_none();
                            this.add_group(&name, first, cx);
                            if shows {
                                this.choose(Chosen::Group(name), cx);
                            }
                        }
                    }
                    Ok(())
                });
                result.unwrap_or(Ok(()))
            },
            window,
            cx,
        );
    }

    fn rename_group(&mut self, old: &str, name: &str, cx: &mut Context<Self>) {
        if self.chosen == Some(Chosen::Group(old.to_owned())) {
            self.chosen = Some(Chosen::Group(name.to_owned()));
        }
        self.change_groups(
            |groups| {
                if let Some(group) = groups.iter_mut().find(|group| group.name == old) {
                    name.clone_into(&mut group.name);
                }
            },
            cx,
        );
    }

    fn delete_group(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let title = format!("Delete the group {name}?");
        let answer: Answer = Box::new(move |_: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.change_groups(|groups| groups.retain(|group| group.name != name), cx);
            })
            .ok();
        });
        Question::new(title)
            .note(Tone::Info, "The registers themselves stay as they are", "")
            .ask(vec![("Delete", answer)], window, cx);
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

    fn matching(&self, cx: &App) -> Vec<&PeripheralEntry> {
        let typed = self.typed(cx).to_lowercase();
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
        for (index, entry) in self.registers.iter().enumerate() {
            rows.push(Row::Register(index));
            if self.opened.contains(&entry.path) {
                let fields = 0..entry.register.fields.len();
                rows.extend(fields.map(|field| Row::Field(index, field)));
            }
        }
        rows
    }

    fn peripheral_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let typed = self.typed(cx).to_lowercase();
        let mut parts = Vec::new();
        let groups = self.groups(cx).into_iter().map(|group| group.name);
        let groups = groups.filter(|name| name.to_lowercase().contains(&typed));
        let groups: Vec<_> = groups.map(Chosen::Group).collect();
        let names = self.matching(cx).into_iter();
        let names: Vec<_> = names.map(|e| Chosen::Peripheral(e.name.clone())).collect();
        let sections = !groups.is_empty() || !self.found.is_empty();
        for (title, entries) in [("Groups", groups), ("Peripherals", names)] {
            if sections && !entries.is_empty() {
                parts.push(section(title, cx));
            }
            for entry in entries {
                parts.push(self.list_entry(parts.len(), entry, cx));
            }
        }
        if !self.found.is_empty() {
            parts.push(section("Registers", cx));
            for register in &self.found {
                let path = register.path.clone();
                let chosen = self.marked.as_ref() == Some(&path);
                let entry = list_line(parts.len(), path.clone(), chosen, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.show_register(&path, cx)));
                parts.push(entry.into_any_element());
            }
        }
        if parts.is_empty() {
            parts.push(text_note("Nothing has this name.", cx));
        }
        v_flex()
            .w(px(210.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .px_3()
                    .pb_2()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search).small().cleanable(true)),
                    )
                    .child(
                        Button::new("new-group")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .tooltip("New group of registers")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.name_group(None, None, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("peripherals")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .font_family(mono(cx))
                    .text_size(px(12.5))
                    .child(v_flex().children(parts)),
            )
    }

    fn list_entry(&self, index: usize, entry: Chosen, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.marked.is_none() && self.chosen.as_ref() == Some(&entry);
        let (Chosen::Peripheral(name) | Chosen::Group(name)) = &entry;
        list_line(index, name.clone(), chosen, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.choose(entry.clone(), cx)))
            .into_any_element()
    }

    /// The name of a group, and what can be done with it.
    fn group_title(&self, name: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let button = |id: &'static str, icon, about: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(crate::git::icon(icon))
                .tooltip(about)
        };
        let (to_rename, to_delete) = (name.to_owned(), name.to_owned());
        h_flex()
            .px_3()
            .pb_2()
            .gap_1()
            .text_size(px(12.5))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.to_owned()),
            )
            .child(div().flex_1())
            .child(
                button("rename-group", assets::IconName::Pencil, "Rename the group").on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.name_group(Some(to_rename.clone()), None, window, cx);
                    }),
                ),
            )
            .child(
                button("delete-group", assets::IconName::Trash, "Delete the group").on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.delete_group(to_delete.clone(), window, cx)
                    }),
                ),
            )
    }

    /// Adds a register to groups, or takes it out of the one on the screen.
    fn group_button(&self, index: usize, path: &str, cx: &mut Context<Self>) -> AnyElement {
        let path = path.to_owned();
        let button = Button::new(("group", index)).ghost().xsmall();
        if let Some(Chosen::Group(name)) = self.chosen.clone() {
            return button
                .icon(IconName::Close)
                .tooltip("Remove from the group")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_member(&name, &path, cx);
                }))
                .into_any_element();
        }
        let groups = self.groups(cx);
        let view = cx.weak_entity();
        button
            .icon(IconName::Plus)
            .tooltip("Add to a group")
            .dropdown_menu(move |mut menu, _, _| {
                for group in &groups {
                    let (view, path) = (view.clone(), path.clone());
                    let name = group.name.clone();
                    let item = PopupMenuItem::new(name.clone())
                        .checked(group.registers.contains(&path))
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.toggle_member(&name, &path, cx))
                                .ok();
                        });
                    menu = menu.item(item);
                }
                if !groups.is_empty() {
                    menu = menu.separator();
                }
                let (view, path) = (view.clone(), path.clone());
                menu.item(
                    PopupMenuItem::new("New group…").on_click(move |_, window, cx| {
                        view.update(cx, |this, cx| {
                            this.name_group(None, Some(path.clone()), window, cx);
                        })
                        .ok();
                    }),
                )
            })
            .into_any_element()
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
            .w_full()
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
        let Some(entry) = self.registers.get(index) else {
            return div().into_any_element();
        };
        let (path, register) = (entry.path.clone(), &entry.register);
        let grouped = matches!(self.chosen, Some(Chosen::Group(_)));
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.secondary_hover);
        let marked = self.marked.as_ref() == Some(&path);
        let active = theme.list_active;
        let value = self.values.get(&path).copied();
        let before = self.previous.get(&path).copied();
        let halted = self.session.read(cx).state().is_halted();
        let changed = halted && before.is_some() && value != before;
        let connected = self.session.read(cx).state().is_connected();
        let text = match entry.known {
            true => shown(register, value, connected),
            false => "–".into(),
        };
        let name = match grouped {
            true => path.clone(),
            false => register.name.clone(),
        };
        let opens = !register.fields.is_empty();
        let opened = self.opened.contains(&path);
        let mut shown = self.value(("register-value", index).into(), text, changed, cx);
        if value.is_none() {
            shown = shown.text_color(muted);
        }
        if register.writable && connected {
            let path = path.clone();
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
        let to_read = path.clone();
        self.line(("register", index).into(), false)
            .group("register")
            .when(marked, |line| line.bg(active))
            .hover(|line| line.bg(hover.opacity(0.5)))
            .when(opens, |line| {
                let name = path.clone();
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
            .child(
                div()
                    .w(px(if grouped { 220. } else { 150. }))
                    .flex_none()
                    .truncate()
                    .child(name),
            )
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
            .child(
                div()
                    .invisible()
                    .group_hover("register", |place| place.visible())
                    .child(self.group_button(index, &path, cx)),
            )
            .into_any_element()
    }

    fn field_row(&self, index: usize, place: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = self.registers.get(index);
        let Some((entry, field)) = entry.and_then(|e| Some((e, e.register.fields.get(place)?)))
        else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.secondary_hover);
        let value = self.values.get(&entry.path).map(|v| field.value(*v));
        let before = self.previous.get(&entry.path).map(|v| field.value(*v));
        let halted = self.session.read(cx).state().is_halted();
        let changed = halted && before.is_some() && value != before;
        let text = value.map_or("–".into(), |value| field_text(field, value));
        let id = index * 64 + place;
        let mut shown = self.value(("field-value", id).into(), text, changed, cx);
        if field.writable && self.session.read(cx).state().is_connected() {
            let path = format!("{}.{}", entry.path, field.name);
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
        let grouped = matches!(self.chosen, Some(Chosen::Group(_)));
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
                    .w(px(if grouped { 168. } else { 98. }))
                    .flex_none()
                    .truncate()
                    .child(field.name.clone()),
            )
            .child(h_flex().w(px(190.)).flex_none().child(shown))
            .child(description(&field.description, cx))
            .into_any_element()
    }
}

/// A register of a group that this chip does not have.
fn unknown(path: String) -> Entry {
    let name = path.split('.').next_back().unwrap_or_default().to_owned();
    Entry {
        path,
        register: PeripheralRegister {
            name,
            description: "This chip has no such register".into(),
            address: 0,
            size: 32,
            readable: false,
            writable: false,
            changes_when_read: false,
            fields: Vec::new(),
        },
        known: false,
    }
}

fn section(title: &'static str, cx: &App) -> AnyElement {
    div()
        .px_3()
        .pt_2()
        .pb_1()
        .font_family(cx.theme().font_family.clone())
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .child(title)
        .into_any_element()
}

fn list_line(index: usize, name: String, chosen: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (active, hover) = (theme.list_active, theme.list_hover);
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
        .child(div().truncate().child(name))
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
            return match text {
                Some(text) => note(text.into()),
                None => super::busy_note(cx),
            };
        }
        let content = match (&self.problem, &self.chosen) {
            (Some(problem), _) => note(problem.clone().into()),
            (None, None) => note("Choose a peripheral to see its registers.".into()),
            (None, Some(Chosen::Group(_))) if self.registers.is_empty() => note(
                "Search a register or open a peripheral, and add registers with + at their end."
                    .into(),
            ),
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
                .track_scroll(&self.scroll)
                .size_full()
                .font_family(mono(cx))
                .text_size(px(12.5))
                .into_any_element()
            }
        };
        let title = match self.chosen.clone() {
            Some(Chosen::Group(name)) => Some(self.group_title(&name, cx)),
            _ => None,
        };
        h_flex()
            .size_full()
            .items_start()
            .child(self.peripheral_list(cx))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .children(title)
                    .child(div().flex_1().min_h_0().child(content)),
            )
            .into_any_element()
    }
}

#[cfg(any(test, feature = "measure"))]
impl PeripheralsView {
    /// As the button beside a register that changes when it is read.
    pub fn read_by_hand(&mut self, path: &str, cx: &mut Context<Self>) {
        self.read_one(path.to_owned(), cx);
    }

    pub fn read_values(&self) -> &HashMap<String, u32> {
        &self.values
    }

    pub fn show_group(&mut self, name: &str, cx: &mut Context<Self>) {
        self.choose(Chosen::Group(name.to_owned()), cx);
    }

    pub fn search(&self) -> Entity<InputState> {
        self.search.clone()
    }

    #[cfg(test)]
    pub fn found(&self) -> Vec<String> {
        self.found.iter().map(|entry| entry.path.clone()).collect()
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
