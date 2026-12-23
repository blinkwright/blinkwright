//! Creates a board of your own in a Zephyr project: first what it begins with,
//! then its name and, for a chip alone, what is connected to it.

use std::path::PathBuf;

use client::board::{Created, Start};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::zephyr::board::{self, CHIPS, Chip, Wiring};

use crate::{
    preferences::controls::{heading, muted, row, switch},
    question::{self, Tone},
    targets::{Entry, List},
};

const WIDTH: Pixels = px(720.);
const HEIGHT: Pixels = px(560.);

#[derive(Clone, Debug, PartialEq)]
enum Base {
    Chip(&'static Chip),
    /// As `west` calls it.
    Board(String),
}

type OnCreated = dyn Fn(Created, &mut Window, &mut App);

pub(crate) struct OwnBoard {
    folder: PathBuf,
    /// The board for which the project is built now.
    current: String,
    list: List<Base>,
    is_reading: bool,
    search: Entity<InputState>,
    chosen: Option<Base>,
    /// The second step, with the name.
    is_naming: bool,
    name: Entity<InputState>,
    title: Entity<InputState>,
    console_tx: Entity<InputState>,
    console_rx: Entity<InputState>,
    led: Entity<InputState>,
    button: Entity<InputState>,
    wiring: Wiring,
    problem: Option<String>,
    on_created: Box<OnCreated>,
}

fn entries(boards: Vec<tools::ZephyrBoard>) -> Vec<Entry<Base>> {
    let chips = CHIPS.iter().map(|chip| {
        let about = "Only the chip. You tell what is connected";
        let maker = tools::maker_of(chip.name).unwrap_or("Nordic Semiconductor");
        let family = tools::family(chip.name);
        Entry::new(
            Base::Chip(chip),
            chip.name.into(),
            about.into(),
            maker,
            &family,
        )
    });
    let boards = boards.into_iter().map(|board| {
        let about = format!("Copy of {}", board.hardware());
        let (maker, family) = (&board.manufacturer, &board.family);
        Entry::new(
            Base::Board(board.id.clone()),
            board.id.clone(),
            about,
            maker,
            family,
        )
        .ranked(1)
    });
    List::sorted(chips.chain(boards).collect())
}

pub(crate) fn open(
    folder: PathBuf,
    current: String,
    on_created: impl Fn(Created, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<OwnBoard> {
    let view = cx.new(|cx| OwnBoard::new(folder, current, Box::new(on_created), window, cx));
    let content = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let cancel = content.clone();
        dialog
            .w(WIDTH)
            .title("Create your own board")
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| {
                // Escape leads back to the list first.
                cancel.update(cx, |this, cx| {
                    let is_first = !this.is_naming;
                    this.is_naming = false;
                    cx.notify();
                    is_first
                })
            })
            .child(content.clone())
    });
    view
}

impl OwnBoard {
    fn new(
        folder: PathBuf,
        current: String,
        on_created: Box<OnCreated>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |example: &'static str| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(example));
            cx.subscribe(&input, |this: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.problem = None;
                    cx.notify();
                }
            })
            .detach();
            input
        };
        let name = input("my_sensor");
        let title = input("Sensor for the greenhouse");
        let (console_tx, console_rx) = (input("P0.06"), input("P0.08"));
        let (led, button) = (input("P0.17"), input("P0.13"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search, like nrf52840"));
        cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        })
        .detach();
        search.update(cx, |input, cx| input.focus(window, cx));
        let place = folder.clone();
        let look =
            cx.background_spawn(async move { entries(client::setup::zephyr_boards(&place)) });
        cx.spawn(async move |this, cx| {
            let entries = look.await;
            this.update(cx, |this, cx| this.show(entries, cx)).ok();
        })
        .detach();
        Self {
            folder,
            current,
            list: List::default(),
            is_reading: true,
            search,
            chosen: None,
            is_naming: false,
            name,
            title,
            console_tx,
            console_rx,
            led,
            button,
            wiring: Wiring::default(),
            problem: None,
            on_created,
        }
    }

    fn show(&mut self, entries: Vec<Entry<Base>>, cx: &mut Context<Self>) {
        self.is_reading = false;
        self.list.set(entries);
        // The own board is often close to the one that is used now.
        let key = self.current.to_lowercase();
        if let Some(entry) = self.list.get(&key) {
            self.chosen = Some(entry.item.clone());
            self.list.choose_maker(Some(entry.maker.clone()));
        }
        self.filter(cx);
        self.list.reveal(&key);
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value();
        self.list.filter(&typed, |_| true);
        cx.notify();
    }

    fn chosen_name(&self) -> String {
        match &self.chosen {
            Some(Base::Chip(chip)) => chip.name.into(),
            Some(Base::Board(id)) => id.clone(),
            None => String::new(),
        }
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chosen.is_some() {
            self.is_naming = true;
            self.problem = None;
            self.name.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    /// As if the user had chosen it, and typed a name and two pins.
    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn fill(&mut self, key: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.is_naming = false;
        let entry = key.and_then(|key| self.list.get(&key.to_lowercase()));
        if let Some(item) = entry.map(|entry| entry.item.clone()) {
            self.chosen = Some(item);
            self.go_on(window, cx);
            for (input, text) in [
                (&self.name, "my_sensor"),
                (&self.console_tx, "P0.06"),
                (&self.led, "P0.17"),
            ] {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        cx.notify();
    }

    fn text(input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().trim().to_owned()
    }

    fn start(&self, cx: &App) -> Result<Start, String> {
        let pin = |input| match Self::text(input, cx) {
            text if text.is_empty() => Ok(None),
            text => text.parse().map(Some),
        };
        match &self.chosen {
            Some(Base::Board(id)) => Ok(Start::Board(id.clone())),
            Some(Base::Chip(chip)) => {
                let wiring = Wiring {
                    console_tx: pin(&self.console_tx)?,
                    console_rx: pin(&self.console_rx)?,
                    led: pin(&self.led)?,
                    button: pin(&self.button)?,
                    ..self.wiring.clone()
                };
                Ok(Start::Chip(chip.name.into(), wiring))
            }
            None => Err("Choose what the board begins with.".into()),
        }
    }

    pub(crate) fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (name, title) = (Self::text(&self.name, cx), Self::text(&self.title, cx));
        let created = self
            .start(cx)
            .and_then(|start| client::board::create(&self.folder, &start, &name, &title, true));
        match created {
            Ok(created) => {
                window.close_dialog(cx);
                let message = format!("The project is now built for {}.", created.board);
                window.push_notification(Notification::success(message), cx);
                (self.on_created)(created, window, cx);
            }
            Err(why) => self.problem = Some(why),
        }
        cx.notify();
    }

    fn first_step(&self, cx: &mut Context<Self>) -> Div {
        let (view, other) = (cx.entity(), cx.entity());
        let list = self.list.view(
            &self.chosen_name(),
            move |maker, _, cx| {
                view.update(cx, |this, cx| {
                    this.list.choose_maker(maker);
                    this.filter(cx);
                });
            },
            move |entry, _, cx| {
                other.update(cx, |this, cx| {
                    this.chosen = Some(entry.item.clone());
                    cx.notify();
                });
            },
            cx,
        );
        v_flex()
            .h_full()
            .gap_3()
            .child(muted(
                "Begin with the board that is closest to yours, or with only the chip.",
                cx,
            ))
            .child(Input::new(&self.search).cleanable(true))
            .child(match self.is_reading {
                true => muted("Reading the boards of Zephyr…", cx).flex_1(),
                false => list,
            })
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .truncate()
                            .child(self.chosen_name()),
                    )
                    .child(
                        Button::new("own-board-next")
                            .primary()
                            .label("Continue")
                            .disabled(self.chosen.is_none())
                            .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx))),
                    ),
            )
    }

    fn field(
        title: &'static str,
        about: &'static str,
        input: &Entity<InputState>,
        cx: &App,
    ) -> Div {
        v_flex()
            .flex_1()
            .gap_1()
            .text_sm()
            .child(title)
            .child(Input::new(input))
            .child(muted(about, cx))
    }

    fn wiring(&self, chip: &Chip, cx: &mut Context<Self>) -> Div {
        let set = |change: fn(&mut Wiring, bool)| {
            let view = cx.entity();
            move |on: bool, _: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| {
                    change(&mut this.wiring, on);
                    this.problem = None;
                    cx.notify();
                });
            }
        };
        let wiring = &self.wiring;
        let has_led = !self.led.read(cx).value().trim().is_empty();
        let has_converter = !chip.soc.starts_with("nrf51");
        v_flex()
            .child(heading(
                "What is connected. Leave empty what you do not have",
                cx,
            ))
            .child(
                h_flex()
                    .py_2()
                    .gap_3()
                    .items_start()
                    .child(Self::field(
                        "Messages out",
                        "TX of the chip",
                        &self.console_tx,
                        cx,
                    ))
                    .child(Self::field(
                        "Messages in",
                        "RX of the chip",
                        &self.console_rx,
                        cx,
                    ))
                    .child(Self::field("Light", "Called led0", &self.led, cx))
                    .child(Self::field(
                        "Button",
                        "To ground, called sw0",
                        &self.button,
                        cx,
                    )),
            )
            .when(has_led, |page| {
                let set = set(|wiring, on| wiring.led_is_high = on);
                page.child(row(
                    "The light shines when its pin is high",
                    Some("Otherwise when it is low, as on most boards of Nordic"),
                    switch("led-high", wiring.led_is_high, set),
                    cx,
                ))
            })
            .child(row(
                "Crystal of 32.768 kHz",
                Some("Without it the chip uses its own clock, which is less exact"),
                switch("crystal", wiring.crystal, set(|w, on| w.crystal = on)),
                cx,
            ))
            .when(has_converter, |page| {
                page.child(row(
                    "Coil for the DC/DC converter",
                    Some(
                        "Saves current. Without the coil on the board, the chip stops at its start",
                    ),
                    switch("converter", wiring.converter, set(|w, on| w.converter = on)),
                    cx,
                ))
            })
            .child(row(
                "Space for MCUboot and two versions of the program",
                Some("For updates without a probe. Otherwise the program gets nearly all flash"),
                switch(
                    "bootloader",
                    wiring.bootloader,
                    set(|w, on| w.bootloader = on),
                ),
                cx,
            ))
    }

    fn second_step(&self, cx: &mut Context<Self>) -> Div {
        let name = Self::text(&self.name, cx);
        let wrong = (!name.is_empty())
            .then(|| board::check_name(&name).err())
            .flatten();
        let has_name = !name.is_empty() && wrong.is_none();
        let place = match has_name {
            true => format!("Its files lie in boards/{name} of this project, so Git keeps them."),
            false => "Its files lie in this project, so Git keeps them.".into(),
        };
        let problem = wrong.or_else(|| self.problem.clone());
        let begins = match &self.chosen {
            Some(Base::Chip(chip)) => format!("Begins with only {}", chip.name),
            _ => format!("Begins as a copy of {}", self.chosen_name()),
        };
        v_flex()
            .h_full()
            .gap_3()
            .child(
                v_flex()
                    .id("own-board-form")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_2()
                    .child(div().font_weight(FontWeight::MEDIUM).child(begins))
                    .child(
                        h_flex()
                            .gap_3()
                            .items_start()
                            .child(Self::field(
                                "Name",
                                "Small letters, digits and _",
                                &self.name,
                                cx,
                            ))
                            .child(Self::field(
                                "Description",
                                "Optional, one line",
                                &self.title,
                                cx,
                            )),
                    )
                    .when_some(
                        match &self.chosen {
                            Some(Base::Chip(chip)) => Some(*chip),
                            _ => None,
                        },
                        |page, chip| page.child(self.wiring(chip, cx)),
                    )
                    .when(matches!(self.chosen, Some(Base::Board(_))), |page| {
                        page.child(question::note(
                            Tone::Info,
                            "The copy has the pins of that board",
                            "Change them afterwards in Project settings → Devices and pins, or in \
                             the files of the board.",
                            cx,
                        ))
                    }),
            )
            .children(problem.map(|why| {
                question::note(
                    Tone::Warning,
                    "The board cannot be created like this",
                    why,
                    cx,
                )
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(muted(place, cx)))
                    .child(
                        Button::new("own-board-back")
                            .label("Back")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_naming = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("own-board-create")
                            .primary()
                            .label("Create the board")
                            .disabled(!has_name)
                            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    ),
            )
    }
}

impl Render for OwnBoard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.is_naming {
            true => self.second_step(cx),
            false => self.first_step(cx),
        };
        div()
            .h(HEIGHT)
            .text_color(cx.theme().foreground)
            .child(page)
    }
}
