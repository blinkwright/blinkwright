//! Plot, memory, terminal and build output, below the editor.

use api::State;
use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        tab::{Tab as TabItem, TabBar},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    ShowLine,
    accesses::AccessesView,
    assembly::AssemblyView,
    heap::HeapView,
    inspector::series_color,
    memory::MemoryView,
    mono,
    peripherals::PeripheralsView,
    plot::{Series, limits, plot},
    serial::SerialView,
    session::Session,
    text::{Text, text_view},
    threads::ThreadsView,
    timeline::TimelineView,
    timing::TimingView,
    traces::WINDOWS,
    variables::VariablesView,
};
use crate::{question::Tone, shell::ShellView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Plot,
    Variables,
    Assembly,
    Memory,
    Peripherals,
    Threads,
    Heap,
    Timeline,
    Timing,
    Accesses,
    Program,
    Serial,
    Output,
    Shell,
}

const TABS: [(Tab, &str); 14] = [
    (Tab::Plot, "Plot"),
    (Tab::Variables, "Variables"),
    (Tab::Assembly, "Assembly"),
    (Tab::Memory, "Memory"),
    (Tab::Peripherals, "Peripherals"),
    (Tab::Threads, "Threads"),
    (Tab::Heap, "Heap"),
    (Tab::Timeline, "Timeline"),
    (Tab::Timing, "Timing"),
    (Tab::Accesses, "Accesses"),
    (Tab::Program, "Program output"),
    (Tab::Serial, "Serial"),
    (Tab::Output, "Build output"),
    (Tab::Shell, "Terminal"),
];

#[cfg(feature = "measure")]
pub fn tab(name: &str) -> Option<Tab> {
    TABS.iter()
        .find(|(_, one)| *one == name)
        .map(|(tab, _)| *tab)
}

pub struct BottomPanel {
    session: Entity<Session>,
    tab: Tab,
    variables: Entity<VariablesView>,
    assembly: Entity<AssemblyView>,
    memory: Entity<MemoryView>,
    peripherals: Entity<PeripheralsView>,
    threads: Entity<ThreadsView>,
    heap: Entity<HeapView>,
    timeline: Entity<TimelineView>,
    timing: Entity<TimingView>,
    accesses: Entity<AccessesView>,
    serial: Entity<SerialView>,
    shell: Entity<ShellView>,
    /// Text for the program.
    input: Entity<InputState>,
    /// Why the program did not get the last one.
    unsent: Option<String>,
    /// Seconds in the plot.
    seconds: u32,
    tabs: Tabs,
}

/// The row of tabs, which can change while one of them has the focus.
struct Tabs {
    focus: FocusHandle,
    shown: Vec<Tab>,
}

impl Tabs {
    /// The bar gives the focus to a place and not to a name. With another tab at
    /// that place, Enter would open what the user has not chosen, so the focus goes
    /// back to the beginning of the bar.
    fn show(&mut self, shown: Vec<Tab>, window: &mut Window, cx: &mut App) {
        if self.shown != shown && self.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        self.shown = shown;
    }
}

impl EventEmitter<ShowLine> for BottomPanel {}

impl BottomPanel {
    pub fn new(
        session: Entity<Session>,
        serial: Entity<SerialView>,
        shell: Entity<ShellView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Send a line to the program"));
        cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let line = input.read(cx).value();
                input.update(cx, |input, cx| input.set_value("", window, cx));
                this.send(line, window, cx);
            }
        })
        .detach();
        let assembly = cx.new(|cx| AssemblyView::new(session.clone(), window, cx));
        cx.subscribe(&assembly, |_, _, line: &ShowLine, cx| cx.emit(line.clone()))
            .detach();
        let timing = cx.new(|cx| TimingView::new(session.clone(), cx));
        cx.subscribe(&timing, |_, _, line: &ShowLine, cx| cx.emit(line.clone()))
            .detach();
        let accesses = cx.new(|cx| AccessesView::new(session.clone(), window, cx));
        cx.subscribe(&accesses, |_, _, line: &ShowLine, cx| cx.emit(line.clone()))
            .detach();
        Self {
            accesses,
            assembly,
            timeline: cx.new(|cx| TimelineView::new(session.clone(), window, cx)),
            timing,
            variables: cx.new(|cx| VariablesView::new(session.clone(), window, cx)),
            memory: cx.new(|cx| MemoryView::new(session.clone(), window, cx)),
            peripherals: cx.new(|cx| PeripheralsView::new(session.clone(), window, cx)),
            threads: cx.new(|cx| ThreadsView::new(session.clone(), cx)),
            heap: cx.new(|cx| HeapView::new(session.clone(), cx)),
            session,
            serial,
            shell,
            tab: Tab::Plot,
            input,
            unsent: None,
            seconds: WINDOWS[0],
            tabs: Tabs {
                focus: cx.focus_handle(),
                shown: Vec::new(),
            },
        }
    }

    fn send(&mut self, line: SharedString, window: &Window, cx: &mut Context<Self>) {
        self.unsent = None;
        let (panel, window) = (cx.weak_entity(), window.window_handle());
        let text = format!("{line}\n");
        let then = move |why: Option<String>, cx: &mut Context<Session>| {
            let Some(why) = why else { return };
            let keep = |panel: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                panel.unsent = Some(why);
                // The user may have begun the next one.
                if panel.input.read(cx).value().is_empty() {
                    let input = panel.input.clone();
                    input.update(cx, |input, cx| input.set_value(line, window, cx));
                }
                cx.notify();
            };
            window
                .update(cx, |_, window, cx| {
                    panel.update(cx, |panel, cx| keep(panel, window, cx)).ok();
                })
                .ok();
        };
        self.session
            .update(cx, |session, cx| session.send_text(text, then, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub fn tab_focus(&self) -> &FocusHandle {
        &self.tabs.focus
    }

    pub fn select(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.assembly.update(cx, |assembly, cx| {
            assembly.set_visible(tab == Tab::Assembly, cx);
        });
        self.variables.update(cx, |variables, cx| {
            variables.set_visible(tab == Tab::Variables, cx);
        });
        self.memory.update(cx, |memory, cx| {
            memory.set_visible(tab == Tab::Memory, cx);
        });
        self.peripherals.update(cx, |peripherals, cx| {
            peripherals.set_visible(tab == Tab::Peripherals, cx);
        });
        self.threads.update(cx, |threads, cx| {
            threads.set_visible(tab == Tab::Threads, cx);
        });
        self.heap.update(cx, |heap, cx| {
            heap.set_visible(tab == Tab::Heap, cx);
        });
        self.timeline.update(cx, |timeline, cx| {
            timeline.set_visible(tab == Tab::Timeline, cx);
        });
        self.timing.update(cx, |timing, cx| {
            timing.set_visible(tab == Tab::Timing, cx);
        });
        self.accesses.update(cx, |accesses, cx| {
            accesses.set_visible(tab == Tab::Accesses, cx);
        });
        if tab == Tab::Serial {
            self.serial.update(cx, SerialView::load_ports);
        }
        if tab == Tab::Shell {
            self.shell.update(cx, ShellView::open);
        }
        cx.notify();
    }

    /// The line for the program, and why it did not get the last one.
    #[cfg(test)]
    pub fn unsent(&self, cx: &App) -> (SharedString, Option<&str>) {
        (self.input.read(cx).value(), self.unsent.as_deref())
    }

    #[cfg(test)]
    pub fn write_line(&self, line: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.clone();
        input.update(cx, |input, cx| input.set_value(line, window, cx));
        self.input.focus_handle(cx).focus(window, cx);
    }

    #[cfg(test)]
    pub fn assembly(&self) -> Entity<AssemblyView> {
        self.assembly.clone()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn variables(&self) -> Entity<VariablesView> {
        self.variables.clone()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn memory(&self) -> Entity<MemoryView> {
        self.memory.clone()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn threads(&self) -> Entity<ThreadsView> {
        self.threads.clone()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn heap(&self) -> Entity<HeapView> {
        self.heap.clone()
    }

    #[cfg(feature = "measure")]
    pub fn accesses(&self) -> Entity<AccessesView> {
        self.accesses.clone()
    }

    #[cfg(feature = "measure")]
    pub fn timeline(&self) -> Entity<TimelineView> {
        self.timeline.clone()
    }

    #[cfg(feature = "measure")]
    pub fn timing(&self) -> Entity<TimingView> {
        self.timing.clone()
    }

    #[cfg(any(test, feature = "measure"))]
    pub fn peripherals(&self) -> Entity<PeripheralsView> {
        self.peripherals.clone()
    }

    /// Whether every frame shows something new while the program runs.
    pub fn is_moving(&self) -> bool {
        self.tab == Tab::Plot
    }

    fn plot(&self, columns: usize, cx: &mut Context<Self>) -> AnyElement {
        let session = self.session.read(cx);
        let plotted: Vec<_> = session
            .traces
            .plotted()
            .filter_map(|(slot, name)| Some((slot, name.to_owned(), session.traces.get(name)?)))
            .collect();
        if plotted.is_empty() {
            let hint = "Numbers of the Live Watch are drawn here while the program runs.";
            return note(hint, cx).into_any_element();
        }
        let end = session.traces.now(*session.state() == State::Running);
        let time = end - f64::from(self.seconds)..end;
        let mut legend = Vec::new();
        let mut series = Vec::new();
        for (slot, name, trace) in &plotted {
            let (values, color) = (limits(trace, &time), series_color(*slot, cx));
            legend.push((
                name.clone(),
                format!("{} to {}", values.start, values.end),
                color,
            ));
            series.push(Series::new(trace, time.clone(), values, columns, color));
        }
        let rate = format!("{:.0} samples/s", session.rate);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let window = WINDOWS.iter().position(|w| *w == self.seconds).unwrap_or(0);
        v_flex()
            .size_full()
            .px_4()
            .pb_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_6()
                    .text_size(px(12.))
                    .children(legend.into_iter().map(|(name, range, color)| {
                        h_flex()
                            .gap_2()
                            .child(div().w(px(12.)).h(px(2.)).bg(color))
                            .child(name)
                            .child(div().text_color(muted).child(range))
                    }))
                    .child(div().flex_1())
                    .child(div().text_color(muted).child(rate))
                    .child(
                        TabBar::new("plot-window")
                            .segmented()
                            .xsmall()
                            .selected_index(window)
                            .on_click(cx.listener(|this, index: &usize, _, cx| {
                                this.seconds = WINDOWS[*index];
                                cx.notify();
                            }))
                            .children(WINDOWS.map(|s| TabItem::new().label(format!("{s} s")))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(plot(series, Some((border, 6)), 1.5)),
            )
            .into_any_element()
    }

    fn terminal(&self, cx: &mut Context<Self>) -> AnyElement {
        let session = self.session.read(cx);
        let connected = session.state().is_connected();
        let text = if session.log.is_empty() {
            let hint = "Text that the program sends over RTT or the SWO pin appears here.";
            note(hint, cx).into_any_element()
        } else {
            text_view("log", &session.log, cx).into_any_element()
        };
        v_flex()
            .size_full()
            .child(div().flex_1().min_h_0().child(text))
            .when(connected, |panel| {
                let unsent = self.unsent.clone().map(|why| {
                    let next = "The line is still here. If the program reads its serial port, \
                                send it under Serial.";
                    crate::question::note(Tone::Warning, why, next, cx)
                });
                panel.child(
                    v_flex()
                        .px_4()
                        .py_2()
                        .gap_2()
                        .children(unsent)
                        .child(Input::new(&self.input).small().font_family(mono(cx))),
                )
            })
            .into_any_element()
    }

    /// Copies or clears the text of a tab.
    fn text_buttons(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let text: fn(&mut Session) -> &mut Text = match self.tab {
            Tab::Program => |session| &mut session.log,
            Tab::Serial => |session| &mut session.serial_text,
            Tab::Output => |session| &mut session.output,
            _ => return None,
        };
        let button = |id: &'static str, icon, name: &'static str| {
            Button::new(id).ghost().xsmall().icon(icon).tooltip(name)
        };
        Some(
            h_flex()
                .pr_3()
                .gap_1()
                .child(
                    button("copy", IconName::Copy, "Copy everything").on_click(cx.listener(
                        move |this, _, _, cx| {
                            let all = this
                                .session
                                .update(cx, |session, _| text(session).to_text());
                            cx.write_to_clipboard(ClipboardItem::new_string(all));
                        },
                    )),
                )
                .child(
                    button("clear", IconName::Delete, "Clear").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                text(session).clear();
                                cx.notify();
                            });
                        },
                    )),
                ),
        )
    }
}

pub fn note(text: &'static str, cx: &App) -> impl IntoElement + use<> {
    div()
        .px_4()
        .text_size(px(12.5))
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

pub fn output_view(session: &Session, cx: &App) -> AnyElement {
    if session.output.is_empty() {
        return note("Messages of the compiler appear here.", cx).into_any_element();
    }
    text_view("output", &session.output, cx).into_any_element()
}

impl Render for BottomPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let columns = window.viewport_size().width.as_f32() as usize / 2;
        let content = match self.tab {
            Tab::Plot => self.plot(columns, cx),
            Tab::Variables => self.variables.clone().into_any_element(),
            Tab::Assembly => self.assembly.clone().into_any_element(),
            Tab::Memory => self.memory.clone().into_any_element(),
            Tab::Peripherals => self.peripherals.clone().into_any_element(),
            Tab::Threads => self.threads.clone().into_any_element(),
            Tab::Heap => self.heap.clone().into_any_element(),
            Tab::Timeline => self.timeline.clone().into_any_element(),
            Tab::Timing => self.timing.clone().into_any_element(),
            Tab::Accesses => self.accesses.clone().into_any_element(),
            Tab::Program => self.terminal(cx),
            Tab::Shell => self.shell.clone().into_any_element(),
            Tab::Serial => self.serial.clone().into_any_element(),
            Tab::Output => output_view(self.session.read(cx), cx),
        };
        // Not every program and probe has them, and they would be in the way.
        let connection = self.session.read(cx).connection();
        let has = |what: fn(&api::Connection) -> bool| connection.is_some_and(what);
        let shown = |tab: Tab| match tab {
            _ if tab == self.tab => true,
            Tab::Threads => has(|connection| connection.system.is_some()),
            Tab::Heap => has(|connection| connection.heap),
            Tab::Timeline | Tab::Timing | Tab::Accesses => has(|connection| connection.swo),
            _ => true,
        };
        let tabs = TABS.into_iter().filter(|(tab, _)| shown(*tab));
        let tabs: Vec<_> = tabs.collect();
        self.tabs
            .show(tabs.iter().map(|(tab, _)| *tab).collect(), window, cx);
        let selected = tabs.iter().position(|(tab, _)| *tab == self.tab);
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .gap_3()
            .child(
                div().track_focus(&self.tabs.focus).child(
                    TabBar::new("bottom-tabs")
                        .underline()
                        .px_4()
                        .selected_index(selected.unwrap_or(0))
                        .children(tabs.iter().map(|(_, name)| TabItem::new().label(*name)))
                        .on_click(cx.listener(move |this, index: &usize, _, cx| {
                            this.select(tabs[*index].0, cx);
                        }))
                        .when_some(self.text_buttons(cx), |bar, buttons| bar.suffix(buttons)),
                ),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(content))
    }
}
