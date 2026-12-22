//! Connects a sensor or another part to a bus: first find it, then say where it
//! is. Everything else comes from Zephyr.

use std::time::Duration;

use api::{DeviceProperty, DeviceTree, FindParts, NewDevice, NewProperty, Part};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{DevicesView, detail::headline};
use crate::{debug::mono, preferences::controls::muted};

const PAUSE: Duration = Duration::from_millis(300);

pub(super) struct Adding {
    bus: String,
    /// `i2c` or `spi`.
    kind: String,
    search: Entity<InputState>,
    /// Only the newest search counts.
    ticket: u64,
    parts: Option<Vec<Part>>,
    problem: Option<String>,
    chosen: Option<Chosen>,
}

struct Chosen {
    part: Part,
    address: Entity<InputState>,
    /// A new pin on SPI.
    select: String,
    needs: Vec<(DeviceProperty, Value)>,
}

enum Value {
    Text(Entity<InputState>),
    Choice(String),
}

/// Like `0x76` or `118`.
fn number(text: &str) -> Option<u32> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

/// `bosch,bme280` is `bme280`, and the second one `bme280_2`.
fn free_name(compatible: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let name = compatible.rsplit(',').next().unwrap_or(compatible);
    let is_plain = |c: char| c.is_ascii_alphanumeric();
    let mut name: String = name
        .chars()
        .map(|c| {
            if is_plain(c) {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, '_');
    }
    let others = (2..).map(|count| format!("{name}_{count}"));
    let mut names = std::iter::once(name.clone()).chain(others);
    names.find(|name| !is_taken(name)).unwrap_or(name)
}

impl DevicesView {
    pub(super) fn begin(
        &mut self,
        bus: &str,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("The name on the chip, like bme280, or a word")
        });
        search.update(cx, |search, cx| search.focus(window, cx));
        cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_parts_soon(cx);
            }
        })
        .detach();
        self.problem = None;
        self.adding = Some(Adding {
            bus: bus.into(),
            kind: kind.into(),
            search,
            ticket: 0,
            parts: None,
            problem: None,
            chosen: None,
        });
        cx.notify();
    }

    fn search_parts_soon(&mut self, cx: &mut Context<Self>) {
        let Some(adding) = &mut self.adding else {
            return;
        };
        adding.ticket += 1;
        let ticket = adding.ticket;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| this.search_parts(ticket, cx))
                .ok();
        })
        .detach();
    }

    fn search_parts(&mut self, ticket: u64, cx: &mut Context<Self>) {
        let Some(adding) = self.adding.as_ref().filter(|one| one.ticket == ticket) else {
            return;
        };
        let search = adding.search.read(cx).value().trim().to_owned();
        if search.len() < 2 {
            return;
        }
        let answer = move |this: &mut Self,
                           result: Result<Vec<Part>, api::Failure>,
                           cx: &mut Context<Self>| {
            let Some(adding) = this.adding.as_mut().filter(|one| one.ticket == ticket) else {
                return;
            };
            match result {
                Ok(mut parts) => {
                    parts.retain(|part| part.bus == adding.kind);
                    adding.parts = Some(parts);
                    adding.problem = None;
                }
                Err(failure) => adding.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), FindParts { search }, answer, cx);
    }

    fn choose(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.selects().to_string();
        let Some(adding) = &mut self.adding else {
            return;
        };
        let field = |text: String, example: &str, window: &mut Window, cx: &mut App| {
            let example = SharedString::from(example.to_owned());
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(example)
                    .default_value(text)
            })
        };
        // The datasheet knows the address. A guess would look like knowledge.
        let address = match adding.kind.as_str() {
            "spi" => field(next, "", window, cx),
            _ => field(String::new(), "0x…", window, cx),
        };
        address.update(cx, |address, cx| address.focus(window, cx));
        cx.observe(&address, |_, _, cx| cx.notify()).detach();
        let needs = part.needs.iter().map(|need| {
            let value = if need.options.is_empty() {
                let input = field(need.value.clone(), "", window, cx);
                cx.observe(&input, |_, _, cx| cx.notify()).detach();
                Value::Text(input)
            } else {
                Value::Choice(need.value.clone())
            };
            (need.clone(), value)
        });
        let needs = needs.collect();
        adding.chosen = Some(Chosen {
            part,
            address,
            select: String::new(),
            needs,
        });
        cx.notify();
    }

    /// How many devices the bus can already select.
    fn selects(&self) -> usize {
        let Some(adding) = &self.adding else { return 0 };
        let devices = self.tree.iter().flat_map(|tree| &tree.devices);
        let bus = devices.into_iter().find(|one| one.name == adding.bus);
        let mut properties = bus.iter().flat_map(|bus| &bus.properties);
        let selects = properties.find(|one| one.name == "cs-gpios");
        let selects = selects.map_or("", |one| one.value.as_str());
        selects
            .split(',')
            .filter(|one| !one.trim().is_empty())
            .count()
    }

    /// What the form says, if it is complete.
    fn new_device(&self, cx: &App) -> Option<NewDevice> {
        let adding = self.adding.as_ref()?;
        let chosen = adding.chosen.as_ref()?;
        let address = number(&chosen.address.read(cx).value())?;
        let needs_pin = adding.kind == "spi" && address as usize >= self.selects();
        if needs_pin && chosen.select.is_empty() {
            return None;
        }
        let properties = chosen.needs.iter().map(|(need, value)| {
            let value = match value {
                Value::Text(input) => input.read(cx).value().trim().to_owned(),
                Value::Choice(value) => value.clone(),
            };
            (!value.is_empty()).then(|| NewProperty {
                name: need.name.clone(),
                value,
            })
        });
        let tree = self.tree.as_ref()?;
        let is_taken = |name: &str| {
            let mut devices = tree.devices.iter();
            devices.any(|one| one.name == name || one.labels.iter().any(|label| label == name))
        };
        Some(NewDevice {
            compatible: chosen.part.compatible.clone(),
            bus: adding.bus.clone(),
            address,
            select: chosen.select.clone(),
            name: free_name(&chosen.part.compatible, is_taken),
            properties: properties.collect::<Option<_>>()?,
        })
    }

    fn connect_chosen(&mut self, cx: &mut Context<Self>) {
        let Some(new) = self.new_device(cx) else {
            return;
        };
        self.problem = None;
        let mut additions = self.additions.clone();
        additions.push(new);
        self.ask(additions, self.changes.clone(), cx);
    }

    /// Shows a device that was just accepted.
    pub(super) fn show_new(&mut self, tree: &DeviceTree, additions: &[NewDevice]) {
        if additions.len() <= self.additions.len() {
            return;
        }
        let new = additions.last().map(|one| one.name.as_str());
        let device = tree
            .devices
            .iter()
            .find(|one| Some(one.name.as_str()) == new);
        self.chosen = device.map(|one| one.path.clone());
        self.adding = None;
    }

    pub(super) fn remove(&mut self, name: &str, cx: &mut Context<Self>) {
        let devices = self.tree.iter().flat_map(|tree| &tree.devices);
        let device = devices.into_iter().find(|one| one.name == name);
        let path = device.map(|one| one.path.clone());
        let mut changes = self.changes.clone();
        changes.retain(|change| Some(&change.device) != path.as_ref());
        let mut additions = self.additions.clone();
        additions.retain(|one| one.name != name);
        self.problem = None;
        self.chosen = None;
        self.ask(additions, changes, cx);
    }

    pub(super) fn form(
        &self,
        adding: &Adding,
        tree: &DeviceTree,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = match &adding.chosen {
            Some(chosen) => format!("{} on {}", chosen.part.compatible, adding.bus),
            None => format!("Connect a part to {}", adding.bus),
        };
        let page = v_flex()
            .id("add-part")
            .flex_1()
            .min_w_0()
            .px_5()
            .py_4()
            .gap_4()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(Button::new("leave-adding").small().label("Back").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.leave();
                            cx.notify();
                        }),
                    )),
            );
        match &adding.chosen {
            Some(chosen) => page.child(self.place(adding, chosen, tree, cx)),
            None => page
                .child(
                    Input::new(&adding.search)
                        .prefix(IconName::Search)
                        .cleanable(true),
                )
                .child(self.results(adding, cx)),
        }
    }

    /// First back to the search, then to the device.
    pub(super) fn leave(&mut self) {
        self.problem = None;
        match &mut self.adding {
            Some(adding) if adding.chosen.is_some() => adding.chosen = None,
            adding => *adding = None,
        }
    }

    fn results(&self, adding: &Adding, cx: &mut Context<Self>) -> Div {
        let list = v_flex().flex_none();
        if let Some(problem) = &adding.problem {
            return list.child(problem.clone());
        }
        let Some(parts) = &adding.parts else {
            let kind = adding.kind.to_uppercase();
            let text = format!("Finds sensors, displays, memories and others for {kind}.");
            return list.child(muted(text, cx));
        };
        if parts.is_empty() {
            let text = "Zephyr has no driver with these words for this bus.";
            return list.child(muted(text, cx));
        }
        let hover = cx.theme().secondary;
        list.children(parts.iter().map(|part| {
            let choice = part.clone();
            v_flex()
                .id(SharedString::from(format!("part-{}", part.compatible)))
                .px_2()
                .py_2()
                .rounded(px(5.))
                .border_b_1()
                .border_color(cx.theme().border)
                .cursor_pointer()
                .hover(|row| row.bg(hover))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(part.compatible.clone()),
                )
                .child(div().text_sm().truncate().child(part.title.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(choice.clone(), window, cx);
                }))
        }))
    }

    fn place(
        &self,
        adding: &Adding,
        chosen: &Chosen,
        tree: &DeviceTree,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_spi = adding.kind == "spi";
        let address = Input::new(&chosen.address).small();
        let address = match is_spi {
            true => field(
                "Number on the bus",
                "Which select pin belongs to it. The first is 0.",
                address,
                cx,
            ),
            false => field(
                "Address",
                "The datasheet tells it. Some parts have two, chosen by a pin.",
                address,
                cx,
            ),
        };
        let number = number(&chosen.address.read(cx).value());
        let needs_pin = is_spi && number.is_some_and(|one| one as usize >= self.selects());
        let mut form = v_flex()
            .flex_none()
            .gap_3()
            .child(div().text_sm().child(chosen.part.title.clone()))
            .child(address);
        if needs_pin {
            let button = self.select_button(chosen, tree, cx);
            let about = "The pin that is wired to CS of the part.";
            form = form.child(field("Select pin", about, button, cx));
        }
        if !chosen.needs.is_empty() {
            form = form.child(headline("The driver needs"));
        }
        for (index, (need, value)) in chosen.needs.iter().enumerate() {
            let control = match value {
                Value::Text(input) => Input::new(input).small().into_any_element(),
                Value::Choice(value) => self.need_button(index, need, value, cx),
            };
            let help = need.help.split("\n\n").next().unwrap_or("").to_owned();
            form = form.child(field(need.name.clone(), help, control, cx));
        }
        form.child(
            h_flex().pt_1().child(
                Button::new("connect")
                    .primary()
                    .label("Connect")
                    .disabled(self.waits || self.new_device(cx).is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.connect_chosen(cx))),
            ),
        )
    }

    /// All pins of the chip, with what uses them.
    fn select_button(
        &self,
        chosen: &Chosen,
        tree: &DeviceTree,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pins = tree.devices.iter().flat_map(|device| &device.pins);
        // A signal of a peripheral only reaches some pins, a plain one all.
        let options = pins.map(|pin| &pin.options).max_by_key(|all| all.len());
        let (options, users) = (options.cloned().unwrap_or_default(), self.users());
        let view = cx.weak_entity();
        let label = match chosen.select.as_str() {
            "" => "Choose…".to_owned(),
            pin => pin.to_owned(),
        };
        Button::new("select-pin")
            .outline()
            .small()
            .dropdown_caret(true)
            .child(div().font_family(mono(cx)).child(label))
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.scrollable(true).max_h(px(320.));
                for option in &options {
                    let text = match users.get(option) {
                        Some(names) => format!("{option}   used by {}", names.join(", ")),
                        None => option.clone(),
                    };
                    let (view, option) = (view.clone(), option.clone());
                    menu = menu.item(PopupMenuItem::new(text).on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| {
                            this.with_chosen(|chosen| chosen.select.clone_from(&option), cx);
                        })
                        .ok();
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn need_button(
        &self,
        index: usize,
        need: &DeviceProperty,
        value: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = if value.is_empty() { "Choose…" } else { value };
        let (view, options) = (cx.weak_entity(), need.options.clone());
        Button::new(SharedString::from(format!("need-{index}")))
            .outline()
            .small()
            .dropdown_caret(true)
            .label(label.to_owned())
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.scrollable(true).max_h(px(320.));
                for option in &options {
                    let (view, option) = (view.clone(), option.clone());
                    let item = PopupMenuItem::new(option.clone());
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let set = |chosen: &mut Chosen| {
                            chosen.needs[index].1 = Value::Choice(option.clone());
                        };
                        view.update(cx, |this, cx| this.with_chosen(set, cx)).ok();
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn with_chosen(&mut self, change: impl FnOnce(&mut Chosen), cx: &mut Context<Self>) {
        let adding = self.adding.as_mut();
        if let Some(chosen) = adding.and_then(|adding| adding.chosen.as_mut()) {
            change(chosen);
        }
        cx.notify();
    }

    /// For the pictures: searches a part, chooses it and connects it.
    #[cfg(feature = "measure")]
    pub(crate) fn add_example(
        &mut self,
        step: usize,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            0 => {
                let (bus, words) = words.split_once(' ').unwrap_or(("i2c0", words));
                let kind = if bus.starts_with("spi") { "spi" } else { "i2c" };
                self.begin(bus, kind, window, cx);
                let Some(adding) = &mut self.adding else {
                    return;
                };
                adding.ticket += 1;
                let (ticket, words) = (adding.ticket, words.to_owned());
                let search = adding.search.clone();
                search.update(cx, |search, cx| search.set_value(words, window, cx));
                self.search_parts(ticket, cx);
            }
            1 => {
                let parts = self.adding.as_ref().and_then(|one| one.parts.as_ref());
                let part = parts.and_then(|parts| parts.first()).cloned();
                let Some(part) = part else { return };
                self.choose(part, window, cx);
                let adding = self.adding.as_ref().filter(|one| one.kind == "i2c");
                let chosen = adding.and_then(|one| one.chosen.as_ref());
                if let Some(address) = chosen.map(|one| one.address.clone()) {
                    address.update(cx, |field, cx| field.set_value("0x76", window, cx));
                }
            }
            _ => self.connect_chosen(cx),
        }
    }
}

fn field(
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let about = about.into();
    h_flex()
        .gap_4()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().child(title.into()))
                .when(!about.is_empty(), |text| text.child(muted(about, cx))),
        )
        .child(div().w(px(180.)).flex_none().child(control))
}

#[cfg(test)]
mod tests {
    use super::{free_name, number};

    #[test]
    fn names_parts_and_reads_addresses() {
        assert_eq!(free_name("bosch,bme280", |_| false), "bme280");
        assert_eq!(free_name("bosch,bme280", |n| n == "bme280"), "bme280_2");
        assert_eq!(free_name("adi,AD4130-adc", |_| false), "ad4130_adc");
        assert_eq!(number(" 0x76 "), Some(0x76));
        assert_eq!((number("118"), number("76h")), (Some(118), None));
    }
}
