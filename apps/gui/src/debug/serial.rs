//! The serial port of the board: what the program writes, and a line to
//! answer.

use api::{ListPorts, PortEntry};
use gpui_kit::{
    component::{
        Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::Project;

use super::{bottom::note, mono, session::Session, text::text_view};

const SPEEDS: [u32; 7] = [9600, 19_200, 38_400, 57_600, 115_200, 460_800, 921_600];

/// Changes the project, and an open port with it.
pub fn change_port(session: &Entity<Session>, change: impl FnOnce(&mut Project), cx: &mut App) {
    let project = session.read(cx).project().clone();
    project.update(cx, |file, cx| file.change(change, cx));
    session.update(cx, |session, cx| session.reopen_serial(cx));
}

/// What the menu offers. Others can stand in the project file.
const FORMATS: [(&str, &str); 6] = [
    ("8N1", "8 bits, the usual one"),
    ("8E1", "8 bits, even parity"),
    ("8O1", "8 bits, odd parity"),
    ("7E1", "7 bits, even parity"),
    ("7O1", "7 bits, odd parity"),
    ("8N2", "8 bits, 2 stop bits"),
];

/// The format is named only if it is not the usual one.
fn speed_label(baud: u32, format: &str) -> String {
    if format.eq_ignore_ascii_case("8N1") {
        format!("{baud} baud")
    } else {
        format!("{baud} baud, {format}")
    }
}

pub struct SerialView {
    session: Entity<Session>,
    ports: Vec<PortEntry>,
    input: Entity<InputState>,
}

impl SerialView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Send a line to the program"));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let text = format!("{}\n", input.read(cx).value());
                input.update(cx, |input, cx| input.set_value("", window, cx));
                this.session
                    .update(cx, |session, cx| session.send_serial(text, cx));
            }
        })
        .detach();
        Self {
            session,
            ports: Vec::new(),
            input,
        }
    }

    /// Looks again which ports there are.
    pub fn load_ports(&mut self, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        self.session.update(cx, |session, cx| {
            session.ask(
                ListPorts {},
                move |_, ports, cx| {
                    view.update(cx, |this, cx| {
                        this.ports = ports.unwrap_or_default();
                        cx.notify();
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    fn port_menu(&self, chosen: &str, cx: &App) -> impl IntoElement + use<> {
        let mut entries = vec![("auto".to_owned(), "Automatic port".to_owned())];
        entries.extend(self.ports.iter().map(|p| (p.id.clone(), p.name.clone())));
        if !entries.iter().any(|(id, _)| id == chosen) {
            entries.push((chosen.to_owned(), chosen.to_owned()));
        }
        let name = entries.iter().find(|(id, _)| id == chosen);
        let name = name.map_or_else(String::new, |(_, name)| name.clone());
        let (session, chosen) = (self.session.clone(), chosen.to_owned());
        let busy = session.read(cx).is_writing();
        Button::new("port")
            .ghost()
            .xsmall()
            .label(name)
            .disabled(busy)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (id, name) in entries.clone() {
                    let session = session.clone();
                    let checked = id == chosen;
                    menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                        move |_, _, cx| {
                            change_port(&session, |project| project.debug.port = id.clone(), cx);
                        },
                    ));
                }
                menu
            })
    }

    fn speed_menu(&self, chosen: u32, format: String, cx: &App) -> impl IntoElement + use<> {
        let session = self.session.clone();
        let busy = session.read(cx).is_writing();
        Button::new("baud")
            .ghost()
            .xsmall()
            .label(speed_label(chosen, &format))
            .disabled(busy)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for speed in SPEEDS {
                    let session = session.clone();
                    let item = PopupMenuItem::new(speed.to_string()).checked(speed == chosen);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        change_port(&session, |project| project.debug.baud = speed, cx);
                    }));
                }
                menu = menu.separator();
                for (name, about) in FORMATS {
                    let session = session.clone();
                    let item = PopupMenuItem::new(format!("{name}: {about}"));
                    let item = item.checked(format.eq_ignore_ascii_case(name));
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        change_port(&session, |project| project.debug.format = name.into(), cx);
                    }));
                }
                menu
            })
    }
}

impl Render for SerialView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let debug = session.project().read(cx).get().debug.clone();
        let open = session.serial().port.is_some();
        let busy = session.is_writing();
        let is_esp = session.is_esp(cx);
        let chosen = if debug.port.is_empty() {
            "auto"
        } else {
            &debug.port
        };
        let text = if session.serial_text.is_empty() {
            let hint = if open {
                "The port is open. Nothing has arrived yet."
            } else {
                "Open the port to see what the program writes."
            };
            note(hint, cx).into_any_element()
        } else {
            text_view("serial", &session.serial_text, cx).into_any_element()
        };
        let port = self.port_menu(chosen, cx).into_any_element();
        let speed = self
            .speed_menu(debug.baud, debug.format.clone(), cx)
            .into_any_element();
        let open_close = Button::new("open-port")
            .xsmall()
            .label(if open { "Close" } else { "Open" })
            .disabled(busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.session.update(cx, |session, cx| {
                    if open {
                        session.close_serial(cx);
                    } else {
                        session.open_serial(cx);
                    }
                });
            }));
        v_flex()
            .size_full()
            .gap_2()
            .child(
                h_flex()
                    .px_3()
                    .gap_2()
                    .child(open_close)
                    .when(open && is_esp, |bar| {
                        bar.child(
                            Button::new("reset-chip")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .tooltip("Start the program again")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session
                                        .update(cx, |session, cx| session.reset_serial(cx));
                                })),
                        )
                    })
                    .child(port)
                    .child(speed),
            )
            .child(div().flex_1().min_h_0().child(text))
            .when(open, |panel| {
                panel.child(
                    div()
                        .px_4()
                        .pb_2()
                        .child(Input::new(&self.input).small().font_family(mono(cx))),
                )
            })
    }
}
