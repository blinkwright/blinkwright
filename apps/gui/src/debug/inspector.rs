//! Variables, call stack, breakpoints and registers, to the right of the
//! editor.

use std::path::PathBuf;

use api::{Format, Interface, Reason, State, Watched, Watchpoint};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Escape, Input, InputEvent, InputState},
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    mono,
    plot::{Series, limits, plot},
    rules::{edit_line, edit_variable, problem, summary, verb},
    session::Session,
    size_text,
    tree::Row,
};
use crate::{OpenProjectSettings, breakpoints::Breakpoints, palette::file_name};

const TREND_WIDTH: f32 = 64.;
const TREND_SECONDS: f64 = 6.;
const MOST_SUGGESTIONS: usize = 8;

/// The user chose a source line in a debug view.
#[derive(Clone)]
pub struct ShowLine {
    pub path: PathBuf,
    pub row: usize,
}

impl EventEmitter<ShowLine> for Inspector {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Watch,
    Locals,
    Registers,
}

/// A value that the user is changing.
struct Editing {
    part: Part,
    expression: String,
    input: Entity<InputState>,
    _events: Subscription,
}

pub struct Inspector {
    session: Entity<Session>,
    /// For a new expression.
    adding: Entity<InputState>,
    /// Names of all variables, for suggestions.
    names: Vec<String>,
    editing: Option<Editing>,
    show_floats: bool,
    /// Names of the sections that show only their title.
    pub folded: Vec<String>,
}

pub fn series_color(slot: usize, cx: &App) -> Hsla {
    let theme = cx.theme();
    [theme.chart_1, theme.chart_2, theme.chart_3][slot]
}

/// The parts of the panel that can be folded.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Cores,
    Watch,
    Locals,
    Stack,
    Breakpoints,
    Registers,
}

impl Section {
    /// How it is remembered.
    fn name(self) -> &'static str {
        match self {
            Self::Cores => "cores",
            Self::Watch => "watch",
            Self::Locals => "locals",
            Self::Stack => "stack",
            Self::Breakpoints => "breakpoints",
            Self::Registers => "registers",
        }
    }
}

/// The user folded or opened a section.
pub struct Folded;

impl EventEmitter<Folded> for Inspector {}

fn hint(text: &'static str, cx: &App) -> Div {
    div()
        .px_4()
        .pt_2()
        .text_size(px(12.5))
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// How one value looks.
struct Shown {
    text: String,
    writable: bool,
    changed: bool,
}

impl Inspector {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let breakpoints = session.read(cx).breakpoints().clone();
        cx.observe(&breakpoints, |_, _, cx| cx.notify()).detach();
        let adding =
            cx.new(|cx| InputState::new(window, cx).placeholder("Add a variable or expression"));
        cx.subscribe_in(
            &adding,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let expression = input.read(cx).value();
                    this.add(&expression, window, cx);
                }
                InputEvent::Focus => this.read_names(cx),
                InputEvent::Change => cx.notify(),
                InputEvent::Blur => {}
            },
        )
        .detach();
        Self {
            session,
            adding,
            names: Vec::new(),
            editing: None,
            show_floats: false,
            folded: Vec::new(),
        }
    }

    fn add(&mut self, expression: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, cx| session.add_watch(expression, cx));
        self.adding
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// The program can have been built again since the last time.
    fn read_names(&mut self, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        self.session.update(cx, |session, cx| {
            session.ask(
                api::ListStatics {},
                move |_, result, cx| {
                    let names = result.unwrap_or_default().into_iter().map(|v| v.name);
                    view.update(cx, |this, cx| {
                        this.names = names.collect();
                        this.names.sort_unstable();
                        cx.notify();
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    // Target

    fn target(&self, cx: &App) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let project = session.project().read(cx).get().clone().with_profile();
        let muted = cx.theme().muted_foreground;
        let device = session.connection().and_then(|one| one.device.as_deref());
        let chip = target_name(&project.target.chip, device, &project.target.board).to_owned();
        let details = match session.connection() {
            Some(connection) if connection.saved => {
                format!("{} · {}", connection.core, connection.description)
            }
            Some(connection) => {
                let interface = match connection.interface {
                    Interface::Swd => "SWD",
                    Interface::Jtag => "JTAG",
                };
                let mut parts = vec![connection.core.clone()];
                parts.extend(
                    connection
                        .voltage_mv
                        .map(|mv| format!("{:.1} V", f64::from(mv) / 1000.0)),
                );
                if connection.probe != "emulator" {
                    let speed = f64::from(connection.speed_khz) / 1000.0;
                    parts.push(format!("{interface} {speed} MHz"));
                }
                parts.push(connection.description.clone());
                parts.join(" · ")
            }
            None => crate::preferences::probe_name(&project.debug.probe),
        };
        h_flex()
            .px_4()
            .pt_3()
            .pb_1()
            .gap_3()
            .child(Icon::new(IconName::Cpu).text_color(muted))
            .child(
                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(div().text_size(px(13.)).truncate().child(chip))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted)
                            .truncate()
                            .child(details),
                    ),
            )
            .child(
                Button::new("target-settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings2)
                    .tooltip("Chip, probe and speed")
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(OpenProjectSettings), cx);
                    }),
            )
    }

    /// Why the program stopped, if that needs words: a fault, or a variable
    /// that has changed.
    fn explanation(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let stop = self.session.read(cx).stop()?;
        let crashed = stop.reason == Reason::Fault;
        if !crashed && stop.explanation.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let color = if crashed { theme.danger } else { theme.warning };
        let title = crashed.then(|| {
            h_flex()
                .gap_2()
                .text_color(color)
                .font_weight(FontWeight::MEDIUM)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child("The program crashed")
        });
        let exact = stop.inexact.then(|| {
            h_flex().pt_2().child(
                Button::new("exact-line")
                    .label("Find the exact line")
                    .small()
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session
                            .update(cx, |session, cx| session.find_exact_line(cx));
                    })),
            )
        });
        Some(
            v_flex()
                .mx_4()
                .mt_3()
                .p_3()
                .gap_1()
                .rounded(px(6.))
                .bg(color.opacity(0.12))
                .text_size(px(12.5))
                .children(title)
                .children(stop.explanation.clone())
                .children(exact),
        )
    }

    // Variables

    fn start_editing(
        &mut self,
        part: Part,
        expression: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let events = cx.subscribe(&input, |this, input, event, cx| {
            let Some(editing) = &this.editing else { return };
            match event {
                InputEvent::PressEnter { .. } => {
                    let value = input.read(cx).value().trim().to_owned();
                    let expression = editing.expression.clone();
                    this.session
                        .update(cx, |session, cx| session.assign(expression, value, cx));
                    this.editing = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.editing = None;
                    cx.notify();
                }
                _ => {}
            }
        });
        self.editing = Some(Editing {
            part,
            expression,
            input,
            _events: events,
        });
        cx.notify();
    }

    /// The text of a value. A click changes it.
    fn value(
        &self,
        part: Part,
        id: ElementId,
        expression: &str,
        shown: Shown,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Shown {
            text,
            writable,
            changed,
        } = shown;
        if let Some(editing) = &self.editing
            && editing.part == part
            && editing.expression == expression
        {
            return div()
                .w(px(130.))
                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                    this.editing = None;
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(Input::new(&editing.input).xsmall().font_family(mono(cx)))
                .into_any_element();
        }
        let (warning, hover) = (cx.theme().warning, cx.theme().secondary_hover);
        let (expression, value) = (expression.to_owned(), text.clone());
        div()
            .id(id)
            .max_w(px(170.))
            .px_1()
            .rounded(px(3.))
            .truncate()
            .when(changed, |text| text.text_color(warning))
            .when(writable, |text| {
                text.cursor_pointer()
                    .hover(|text| text.bg(hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let (expression, value) = (expression.clone(), value.clone());
                        this.start_editing(part, expression, value, window, cx);
                    }))
            })
            .child(text)
            .into_any_element()
    }

    fn row(
        &self,
        part: Part,
        index: usize,
        row: &Row,
        large: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = match part {
            Part::Watch => "watch",
            _ => "local",
        };
        let id =
            |what: &str| ElementId::from((SharedString::from(format!("{name}-{what}")), index));
        let muted = cx.theme().muted_foreground;
        let (text, kind, error) = match &row.value {
            Some(Watched::Value(value)) => (value.text.clone(), value.type_name.clone(), None),
            Some(Watched::Error(error)) => ("–".into(), String::new(), Some(error.clone())),
            None => ("–".into(), String::new(), None),
        };
        let editable = row
            .variable()
            .is_some_and(|v| v.writable && v.children.is_empty());
        let value = self.value(
            part,
            id("value"),
            &row.expression,
            Shown {
                text,
                writable: editable,
                // While the program runs, everything changes.
                changed: row.changed && self.session.read(cx).state().is_halted(),
            },
            cx,
        );
        let expression = row.expression.clone();
        let opens = row.can_open();
        let icon = if row.opened {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        h_flex()
            .id(id("row"))
            .group("variable")
            .h(px(if large { 44. } else { 25. }))
            .pl(px(6. + 14. * row.depth as f32))
            .pr_3()
            .gap_1()
            .font_family(mono(cx))
            .text_size(px(12.5))
            .child(
                div()
                    .id(id("open"))
                    .flex_none()
                    .size(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(opens, |mark| {
                        mark.cursor_pointer()
                            .child(Icon::new(icon).xsmall().text_color(muted))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |session, cx| match part {
                                    Part::Watch => session.toggle_watch(&expression, cx),
                                    _ => session.toggle_local(&expression, cx),
                                });
                            }))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(div().truncate().child(row.name.clone()))
                    .when(large, |names| {
                        let below = error.clone().unwrap_or(kind);
                        names.child(
                            div()
                                .id(id("below"))
                                .text_size(px(11.))
                                .text_color(muted)
                                .truncate()
                                .child(below)
                                .when_some(error, |text, whole| {
                                    text.tooltip(move |window, cx| {
                                        Tooltip::new(whole.clone()).build(window, cx)
                                    })
                                }),
                        )
                    }),
            )
            .child(value)
    }

    fn watch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.session.read(cx).watch.rows();
        let mut list = v_flex();
        for (index, row) in rows.iter().enumerate() {
            let top = row.depth == 0;
            let trend = self.trend(index, &row.expression, cx);
            let expression = row.expression.clone();
            let line = self.row(Part::Watch, index, row, top, cx).children(trend);
            list = list.child(line.when(top, |line| {
                line.child(
                    div()
                        .invisible()
                        .group_hover("variable", |button| button.visible())
                        .child(
                            Button::new(("unwatch", index))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session.update(cx, |session, cx| {
                                        session.remove_watch(&expression, cx);
                                    });
                                })),
                        ),
                )
            }));
        }
        list
    }

    /// The last seconds of a number. A click adds it to the plot.
    fn trend(
        &self,
        index: usize,
        expression: &str,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let session = self.session.read(cx);
        let trace = session.traces.get(expression)?;
        let end = session.traces.now(*session.state() == State::Running);
        let time = end - TREND_SECONDS..end;
        let slot = session.traces.slot(expression);
        let color = match slot {
            Some(slot) => series_color(slot, cx),
            None => cx.theme().muted_foreground.opacity(0.6),
        };
        let values = limits(trace, &time);
        let line = Series::new(trace, time, values, TREND_WIDTH as usize, color);
        let expression = expression.to_owned();
        Some(
            div()
                .id(("trend", index))
                .flex_none()
                .ml_2()
                .w(px(TREND_WIDTH))
                .h(px(20.))
                .cursor_pointer()
                .child(plot(vec![line], None, 1.0))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let fits = this.session.update(cx, |session, cx| {
                        cx.notify();
                        session.traces.toggle_plot(&expression)
                    });
                    if !fits {
                        use gpui_kit::component::{WindowExt as _, notification::Notification};
                        let message = "The plot is full. Click the trend of another variable to \
                                       remove that one first.";
                        window.push_notification(Notification::info(message), cx);
                    }
                })),
        )
    }

    fn add_line(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let input = self.adding.read(cx);
        let text = input.value().trim().to_lowercase();
        let focused = input.focus_handle(cx).is_focused(window);
        let suggestions: Vec<String> = if text.is_empty() || !focused {
            Vec::new()
        } else {
            let fits = |name: &&String| name.to_lowercase().contains(&text);
            let found = self.names.iter().filter(fits);
            found.take(MOST_SUGGESTIONS).cloned().collect()
        };
        let hover = cx.theme().sidebar_accent;
        v_flex()
            .px_4()
            .pt_2()
            .child(Input::new(&self.adding).small().font_family(mono(cx)))
            .children(suggestions.into_iter().enumerate().map(|(index, name)| {
                let chosen = name.clone();
                div()
                    .id(("suggestion", index))
                    .h(px(24.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .font_family(mono(cx))
                    .text_size(px(12.5))
                    .cursor_pointer()
                    .hover(|row| row.bg(hover))
                    .child(name)
                    // Before the input loses the focus and the list closes.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.add(&chosen, window, cx);
                            cx.stop_propagation();
                        }),
                    )
            }))
    }

    fn locals(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.session.read(cx).locals.rows();
        if rows.is_empty() {
            return hint("This function has no local variables.", cx);
        }
        let mut list = v_flex();
        for (index, row) in rows.iter().enumerate() {
            list = list.child(self.row(Part::Locals, index, row, false, cx));
        }
        list
    }

    fn format_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (name, next) = match self.session.read(cx).format() {
            Format::Automatic => ("Decimal", Format::Hex),
            Format::Hex => ("Hexadecimal", Format::Binary),
            Format::Binary => ("Binary", Format::Automatic),
        };
        Button::new("format")
            .ghost()
            .xsmall()
            .label(name)
            .tooltip("How numbers are shown")
            .on_click(cx.listener(move |this, _, _, cx| {
                this.session
                    .update(cx, |session, cx| session.set_format(next, cx));
            }))
    }

    // Places in the program

    /// Where each core stands. A click looks at that one.
    fn cores(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let cores = self.session.read(cx).cores().cloned();
        let cores = cores.unwrap_or_default();
        let theme = cx.theme();
        let (muted, warning) = (theme.muted_foreground, theme.warning);
        let hover = theme.sidebar_accent;
        let font = mono(cx);
        let rows = cores.cores.into_iter().map(|core| {
            let name = match &core.function {
                _ if !core.is_used => "not started yet".to_owned(),
                Some(function) => function.clone(),
                None => format!("{:#010x}", core.address),
            };
            let place = core.location.as_ref().filter(|_| core.is_used);
            let place = place.map(|place| format!("{}:{}", file_name(&place.file), place.line));
            let chosen = core.index == cores.selected;
            let index = core.index;
            h_flex()
                .id(("core", index as usize))
                .debug_selector(move || format!("core-{index}"))
                .px_4()
                .h(px(26.))
                .gap_3()
                .text_size(px(12.5))
                .cursor_pointer()
                .hover(|row| row.bg(hover))
                .when(chosen, |row| row.bg(warning.opacity(0.12)))
                .child(
                    h_flex()
                        .w(px(70.))
                        .flex_none()
                        .gap_1()
                        .child(
                            div()
                                .size(px(14.))
                                .children(chosen.then(|| Icon::new(IconName::Check).xsmall())),
                        )
                        .child(format!("Core {index}")),
                )
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .when(!core.is_used, |name| name.text_color(muted))
                        .when(core.is_used, |name| name.font_family(font.clone()))
                        .child(name),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(font.clone())
                        .text_color(muted)
                        .children(place),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.session
                        .update(cx, |session, cx| session.choose_core(&core, cx));
                }))
        });
        v_flex().children(rows)
    }

    fn call_stack(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let chosen = session.frame();
        let frames = session.frames.clone();
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let hover = cx.theme().sidebar_accent;
        let font = mono(cx);
        v_flex().children(frames.into_iter().enumerate().map(|(index, frame)| {
            let place = match &frame.location {
                Some(location) => format!("{}:{}", file_name(&location.file), location.line),
                None => format!("{:#010x}", frame.address),
            };
            h_flex()
                .id(("frame", index))
                .px_4()
                .h(px(26.))
                .gap_3()
                .justify_between()
                .font_family(font.clone())
                .text_size(px(12.5))
                .cursor_pointer()
                .hover(|row| row.bg(hover))
                .when(index == chosen, |row| row.bg(warning.opacity(0.12)))
                .child(div().flex_1().truncate().child(frame.function))
                .child(div().flex_none().text_color(muted).child(place))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.session
                        .update(cx, |session, cx| session.choose_frame(index, cx));
                }))
        }))
    }

    /// How full the stack is, with the highest use if it is measured.
    fn stack_use(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let stack = self.session.read(cx).stack_use.clone()?;
        let used = stack.used?;
        let size = (stack.top - stack.limit).max(1);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let part = |bytes: u32| relative((bytes as f32 / size as f32).min(1.0));
        let most = stack.highest.unwrap_or(used);
        let color = if stack.overflow || most as f32 > size as f32 * 0.9 {
            theme.danger
        } else {
            theme.primary
        };
        let mut text = format!("{} of {} used", size_text(used), size_text(size));
        if let Some(highest) = stack.highest {
            text.push_str(&format!(", {} at most", size_text(highest)));
        }
        let about = "Fills the free part of the stack with a pattern, to show the highest use at \
                     the next stops";
        Some(
            v_flex()
                .px_4()
                .pt_2()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(format!("Stack: {text}"))
                        .when(stack.highest.is_none() && stack.thread.is_none(), |line| {
                            line.child(
                                Button::new("measure-stack")
                                    .ghost()
                                    .xsmall()
                                    .label("Measure")
                                    .tooltip(about)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.session
                                            .update(cx, |session, cx| session.measure_stack(cx));
                                    })),
                            )
                        }),
                )
                .child(
                    div()
                        .relative()
                        .h(px(4.))
                        .rounded(px(2.))
                        .bg(border)
                        .child(
                            div()
                                .absolute()
                                .h_full()
                                .rounded(px(2.))
                                .bg(color.opacity(0.35))
                                .w(part(most)),
                        )
                        .child(
                            div()
                                .absolute()
                                .h_full()
                                .rounded(px(2.))
                                .bg(color)
                                .w(part(used)),
                        ),
                )
                .when(stack.overflow, |view| {
                    view.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(color)
                            .child("The stack is too small and overwrites other memory."),
                    )
                }),
        )
    }

    pub fn fold(&mut self, section: Section, cx: &mut Context<Self>) {
        let name = section.name();
        match self.folded.iter().position(|one| one == name) {
            Some(index) => drop(self.folded.remove(index)),
            None => self.folded.push(name.into()),
        }
        cx.emit(Folded);
        cx.notify();
    }

    /// A title that stands out, with something at its right, and what is below
    /// it. A click on the title hides that.
    fn section(
        &self,
        section: Section,
        title: &'static str,
        beside: Option<AnyElement>,
        content: impl FnOnce(&Self, &mut Context<Self>) -> Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_open = !self.folded.iter().any(|name| name == section.name());
        let theme = cx.theme();
        let (icon, hover) = match is_open {
            true => (IconName::ChevronDown, theme.secondary_hover),
            false => (IconName::ChevronRight, theme.secondary_hover),
        };
        let header = h_flex()
            .id(section.name())
            .debug_selector(move || format!("section-{}", section.name()))
            .h(px(32.))
            .flex_none()
            .pl_2()
            .pr_3()
            .gap_1()
            .bg(theme.secondary)
            .border_t_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(move |header| header.bg(hover))
            .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(title),
            )
            .children(beside.map(|beside| {
                // A click there is not for the title.
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(beside)
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.fold(section, cx)));
        let content = is_open.then(|| content(self, cx).pt_1().pb_3());
        v_flex().flex_none().child(header).children(content)
    }

    fn breakpoints_beside(&self, cx: &App) -> AnyElement {
        let slots = self.session.read(cx).slots.map(|slots| {
            let help = format!(
                "The chip can stop at {} lines and for {} variables at once. Taken: {} and {}",
                slots.lines, slots.variables, slots.lines_used, slots.variables_used
            );
            div()
                .id("breakpoint-slots")
                .child(format!("{} of {}", slots.lines_used, slots.lines))
                .tooltip(move |window, cx| Tooltip::new(help.clone()).build(window, cx))
        });
        h_flex()
            .gap_2()
            .children(slots)
            .child(self.add_variable_button(cx))
            .into_any_element()
    }

    fn add_variable_button(&self, cx: &App) -> impl IntoElement + use<> {
        let breakpoints = self.session.read(cx).breakpoints().clone();
        Button::new("add-variable")
            .ghost()
            .xsmall()
            .icon(IconName::Plus)
            .tooltip("Stop when a variable changes")
            .on_click(move |_, window, cx| edit_variable(&breakpoints, None, window, cx))
    }

    fn breakpoints(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = self.session.read(cx).breakpoints().clone();
        let breakpoints = entity.read(cx);
        let mut points = Vec::new();
        for (path, row, enabled) in breakpoints.iter() {
            let rule = breakpoints.rule(path, row);
            let hits = breakpoints.hits(path, row);
            points.push(Point {
                name: format!("{}:{}", file_name(path), row + 1),
                enabled,
                summary: rule.and_then(|rule| summary(rule, hits)),
                problem: problem(breakpoints.state(path, row), row + 1),
                target: Target::Line(path.to_owned(), row),
            });
        }
        for variable in breakpoints.variables() {
            let watchpoint = &variable.watchpoint;
            let status = breakpoints.variable_state(watchpoint);
            let hits = status.map_or(0, |status| status.hits);
            points.push(Point {
                name: format!("{} {}", watchpoint.expression, verb(watchpoint.access)),
                enabled: variable.enabled,
                summary: summary(&watchpoint.rule, hits),
                problem: problem(status.map(|status| &status.state), 0),
                target: Target::Variable(watchpoint.clone()),
            });
        }
        if points.is_empty() {
            return hint("Click beside a line number to stop there.", cx);
        }
        let mut rows = v_flex();
        for (index, point) in points.into_iter().enumerate() {
            rows = rows.child(point_row(index, point, &entity, cx));
        }
        rows
    }

    // Registers

    fn registers(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let session = self.session.read(cx);
        let is_float = |name: &str| name.starts_with('s') && name[1..].parse::<u8>().is_ok();
        let old = &session.old_registers;
        let all: Vec<_> = session
            .registers
            .iter()
            .filter(|register| self.show_floats || !is_float(&register.name))
            .map(|register| {
                let changed = old
                    .get(&register.name)
                    .is_some_and(|v| *v != register.value);
                let text = if is_float(&register.name) {
                    format!("{}", f32::from_bits(register.value))
                } else {
                    format!("{:08X}", register.value)
                };
                (register.name.clone(), text, changed)
            })
            .collect();
        let has_floats = session.registers.iter().any(|r| is_float(&r.name));
        let muted = cx.theme().muted_foreground;
        let half = all.len().div_ceil(2);
        let columns: Vec<_> = all
            .chunks(half.max(1))
            .enumerate()
            .map(|(column, registers)| {
                let mut lines = v_flex().flex_1().overflow_hidden();
                for (index, (name, text, changed)) in registers.iter().enumerate() {
                    let id = ElementId::from(("register", column * half + index));
                    // Only numbers that people write back as they see them.
                    let value = self.value(
                        Part::Registers,
                        id,
                        &format!("${name}"),
                        Shown {
                            text: if is_float(name) {
                                text.clone()
                            } else {
                                format!("0x{text}")
                            },
                            writable: true,
                            changed: *changed,
                        },
                        cx,
                    );
                    lines = lines.child(
                        h_flex()
                            .h(px(22.))
                            .justify_between()
                            .child(div().text_color(muted).child(name.clone()))
                            .child(value),
                    );
                }
                lines
            })
            .collect();
        v_flex()
            .child(
                h_flex()
                    .items_start()
                    .px_4()
                    .gap_4()
                    .font_family(mono(cx))
                    .text_size(px(12.))
                    .children(columns),
            )
            .when(has_floats, |list| {
                let label = if self.show_floats {
                    "Hide floating point registers"
                } else {
                    "Show floating point registers"
                };
                list.child(
                    h_flex().px_2().pt_1().child(
                        Button::new("floats")
                            .ghost()
                            .xsmall()
                            .label(label)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_floats = !this.show_floats;
                                cx.notify();
                            })),
                    ),
                )
            })
    }
}

/// A breakpoint in the list.
struct Point {
    name: String,
    enabled: bool,
    /// Its rule.
    summary: Option<String>,
    problem: Option<String>,
    target: Target,
}

#[derive(Clone)]
enum Target {
    Line(PathBuf, usize),
    Variable(Watchpoint),
}

fn point_row(
    index: usize,
    point: Point,
    breakpoints: &Entity<Breakpoints>,
    cx: &mut Context<Inspector>,
) -> impl IntoElement + use<> {
    let (muted, hover) = (cx.theme().muted_foreground, cx.theme().sidebar_accent);
    let below = point.problem.filter(|_| point.enabled).or(point.summary);
    let group = SharedString::from(format!("point-{index}"));
    let change = |run: fn(&mut Breakpoints, &Target, bool)| {
        let (breakpoints, target) = (breakpoints.clone(), point.target.clone());
        move |on: bool, cx: &mut App| {
            breakpoints.update(cx, |breakpoints, cx| {
                run(breakpoints, &target, on);
                cx.notify();
            });
        }
    };
    let enable = change(|breakpoints, target, on| match target {
        Target::Line(path, row) => breakpoints.set_enabled(path, *row, on),
        Target::Variable(watchpoint) => breakpoints.enable_variable(&watchpoint.expression, on),
    });
    let remove = change(|breakpoints, target, _| match target {
        Target::Line(path, row) => breakpoints.toggle(path, *row),
        Target::Variable(watchpoint) => breakpoints.remove_variable(&watchpoint.expression),
    });
    let (edited, edit) = (breakpoints.clone(), point.target.clone());
    let target = point.target;
    h_flex()
        .group(group.clone())
        .debug_selector(move || format!("point-{index}"))
        .min_h(px(28.))
        .px_4()
        .gap_2()
        .child(
            Checkbox::new(("enabled", index))
                .small()
                .checked(point.enabled)
                .on_click(move |on, _, cx| enable(*on, cx)),
        )
        .child(
            v_flex()
                .id(("place", index))
                .flex_1()
                .overflow_hidden()
                .px_1()
                .rounded(px(3.))
                .cursor_pointer()
                .hover(|place| place.bg(hover))
                .font_family(mono(cx))
                .text_size(px(12.5))
                .child(div().truncate().child(point.name))
                .children(below.map(|text| {
                    div()
                        .text_size(px(11.))
                        .text_color(muted)
                        .truncate()
                        .child(text)
                }))
                .on_click(cx.listener(move |_, _, _, cx| {
                    if let Target::Line(path, row) = &target {
                        cx.emit(ShowLine {
                            path: path.clone(),
                            row: *row,
                        });
                    }
                })),
        )
        .child(
            h_flex()
                .invisible()
                .group_hover(group, |buttons| buttons.visible())
                .child(div().debug_selector(move || format!("point-buttons-{index}")))
                .child(
                    Button::new(("edit", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Settings2)
                        .tooltip("Condition, count and message")
                        .on_click(move |_, window, cx| match &edit {
                            Target::Line(path, row) => {
                                edit_line(&edited, path, *row, window, cx);
                            }
                            Target::Variable(watchpoint) => {
                                edit_variable(&edited, Some(watchpoint.clone()), window, cx);
                            }
                        }),
                )
                .child(
                    Button::new(("remove", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(move |_, _, cx| remove(true, cx)),
                ),
        )
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let halted = session.state().is_halted();
        let running = *session.state() == State::Running;
        let has_cores = session.cores().is_some();
        let stack = session.stack_use.as_ref();
        let thread = stack.and_then(|stack| stack.thread.clone());
        let thread = thread.map(IntoElement::into_any_element);
        let format = self.format_button(cx).into_any_element();
        let slots = self.breakpoints_beside(cx);
        let adding = self.add_line(window, cx).into_any_element();
        let cores = |this: &Self, cx: &mut Context<Self>| v_flex().child(this.cores(cx));
        let watch =
            |this: &Self, cx: &mut Context<Self>| v_flex().child(this.watch(cx)).child(adding);
        let watch = self.section(Section::Watch, "Live Watch", Some(format), watch, cx);
        let cores = has_cores.then(|| {
            let beside = h_flex().child("Halt and run together").into_any_element();
            self.section(Section::Cores, "Cores", Some(beside), cores, cx)
        });
        let locals = |this: &Self, cx: &mut Context<Self>| v_flex().child(this.locals(cx));
        let locals =
            halted.then(|| self.section(Section::Locals, "Local variables", None, locals, cx));
        let frames = |this: &Self, cx: &mut Context<Self>| {
            let frames = v_flex().child(this.call_stack(cx));
            frames.children(this.stack_use(cx))
        };
        let help = |_: &Self, cx: &mut Context<Self>| {
            hint("Halt the program to see them, and local variables.", cx)
        };
        let stack = if halted {
            Some(self.section(Section::Stack, "Call stack", thread, frames, cx))
        } else {
            running
                .then(|| self.section(Section::Stack, "Call stack and registers", None, help, cx))
        };
        let points = |this: &Self, cx: &mut Context<Self>| v_flex().child(this.breakpoints(cx));
        let points = self.section(Section::Breakpoints, "Breakpoints", Some(slots), points, cx);
        let registers = |this: &Self, cx: &mut Context<Self>| v_flex().child(this.registers(cx));
        let registers =
            halted.then(|| self.section(Section::Registers, "Core registers", None, registers, cx));
        v_flex()
            .id("inspector")
            .size_full()
            .overflow_y_scroll()
            .pb_4()
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .flex_none()
                    .pb_3()
                    .child(self.target(cx))
                    .children(self.explanation(cx)),
            )
            .children(cores)
            .child(watch)
            .children(locals)
            .children(stack)
            .child(points)
            .children(registers)
    }
}

/// A project of Zephyr names a board and not a chip. The connected chip then
/// tells its name.
fn target_name<'a>(chip: &'a str, device: Option<&'a str>, board: &'a str) -> &'a str {
    let names = [chip, device.unwrap_or_default(), board];
    let known = names.into_iter().find(|name| !name.is_empty());
    known.unwrap_or("No chip chosen")
}

#[cfg(test)]
mod tests {
    use super::target_name;

    #[test]
    fn a_project_with_only_a_board_shows_its_chip() {
        let board = "nrf54l15dk/nrf54l15/cpuapp";
        assert_eq!(target_name("", Some("nRF54L15"), board), "nRF54L15");
        assert_eq!(target_name("", None, board), board);
        assert_eq!(
            target_name("nRF54L15_M33", Some("nRF54L15"), ""),
            "nRF54L15_M33"
        );
        assert_eq!(target_name("", None, ""), "No chip chosen");
    }
}
