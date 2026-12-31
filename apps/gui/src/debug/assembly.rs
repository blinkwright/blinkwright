//! The instructions of a function, mixed with its source lines.

use std::{path::PathBuf, rc::Rc};

use api::{Assembly, GetAssembly};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    ShowLine, mono,
    session::{Session, ask},
};

const ROW: Pixels = px(20.);

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Source {
        path: PathBuf,
        /// Counts from 0.
        row: usize,
        text: SharedString,
    },
    Instruction {
        address: u32,
        code: SharedString,
        name: SharedString,
        arguments: SharedString,
        target: Option<u32>,
    },
}

pub struct AssemblyView {
    session: Entity<Session>,
    input: Entity<InputState>,
    /// A function or an address. Empty follows the program.
    wanted: String,
    function: Option<String>,
    rows: Rc<Vec<Row>>,
    problem: Option<String>,
    visible: bool,
    scroll: UniformListScrollHandle,
    /// Late answers to older questions are ignored.
    question: usize,
}

impl EventEmitter<ShowLine> for AssemblyView {}

impl AssemblyView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Function or address"));
        cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.wanted = input.read(cx).value().trim().to_owned();
                this.read(cx);
            }
        })
        .detach();
        cx.subscribe(&session, |this, _, event, cx| {
            if matches!(event, super::SessionEvent::Place) {
                this.program_moved(cx);
            }
        })
        .detach();
        // The chosen function arrives after the stop.
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self {
            session,
            input,
            wanted: String::new(),
            function: None,
            rows: Rc::default(),
            problem: None,
            visible: false,
            scroll: UniformListScrollHandle::new(),
            question: 0,
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.program_moved(cx);
        }
    }

    #[cfg(test)]
    pub fn function(&self) -> Option<&str> {
        self.function.as_deref()
    }

    /// Where the function stands that the user looks at.
    fn current(&self, cx: &App) -> Option<u32> {
        let session = self.session.read(cx);
        let stop = session.stop()?;
        Some(match session.frame() {
            frame if frame == stop.frame => stop.address,
            frame => session.frames.get(frame)?.address,
        })
    }

    fn program_moved(&mut self, cx: &mut Context<Self>) {
        if !self.visible || !self.wanted.is_empty() {
            cx.notify();
            return;
        }
        match self.current(cx) {
            Some(address) if self.row_of(address).is_some() => self.reveal(address),
            Some(_) => self.read(cx),
            None => {}
        }
        cx.notify();
    }

    fn row_of(&self, address: u32) -> Option<usize> {
        let here =
            |row: &Row| matches!(row, Row::Instruction { address: at, .. } if *at == address);
        self.rows.iter().position(here)
    }

    fn reveal(&self, address: u32) {
        if let Some(row) = self.row_of(address) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    fn go_to(&mut self, place: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(place.clone(), window, cx);
        });
        self.wanted = place;
        self.read(cx);
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let address = self.current(cx);
        let place = if self.wanted.is_empty() {
            match address {
                Some(address) => format!("{address:#x}"),
                None => return,
            }
        } else {
            self.wanted.clone()
        };
        self.question += 1;
        let question = self.question;
        // An address of the user can be in the middle of a long function.
        let number = place.strip_prefix("0x");
        let wanted = number.and_then(|number| u32::from_str_radix(number, 16).ok());
        ask(
            &self.session,
            GetAssembly { place },
            move |this, result, cx| {
                if question != this.question {
                    return;
                }
                match result {
                    Ok(assembly) => {
                        this.problem = None;
                        this.function = assembly.function.clone();
                        this.rows = Rc::new(rows(assembly));
                        match wanted {
                            Some(address) => this.reveal(address & !1),
                            None => this.scroll.scroll_to_item(0, ScrollStrategy::Top),
                        }
                    }
                    Err(failure) => {
                        this.problem = Some(failure.message);
                        this.function = None;
                        this.rows = Rc::default();
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let follows = self.wanted.is_empty();
        let function = self.function.clone();
        h_flex()
            .px_4()
            .pb_2()
            .gap_2()
            .child(
                div()
                    .w(px(220.))
                    .child(Input::new(&self.input).small().font_family(mono(cx))),
            )
            .child(
                Button::new("follow")
                    .ghost()
                    .small()
                    .label("Follow the program")
                    .disabled(follows)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go_to(String::new(), window, cx);
                    })),
            )
            .child(div().flex_1())
            .children(function.map(|function| {
                div()
                    .font_family(mono(cx))
                    .text_size(px(12.5))
                    .text_color(cx.theme().muted_foreground)
                    .child(function)
            }))
    }

    fn lines(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.rows.clone();
        let current = self.current(cx);
        let view = cx.entity();
        uniform_list("assembly", rows.len(), move |range, _, cx| {
            range
                .map(|index| line(index, &rows[index], current, &view, cx))
                .collect()
        })
        .track_scroll(&self.scroll)
        .size_full()
        .font_family(mono(cx))
        .text_size(px(12.5))
    }
}

fn rows(assembly: Assembly) -> Vec<Row> {
    let mut rows = Vec::with_capacity(assembly.instructions.len() * 2);
    for instruction in assembly.instructions {
        if let (Some(source), Some(location)) = (instruction.source, instruction.location) {
            rows.push(Row::Source {
                path: location.file,
                row: location.line.saturating_sub(1) as usize,
                text: source.into(),
            });
        }
        rows.push(Row::Instruction {
            address: instruction.address,
            code: instruction.code.into(),
            name: instruction.name.into(),
            arguments: instruction.arguments.into(),
            target: instruction.target,
        });
    }
    rows
}

fn line(
    index: usize,
    row: &Row,
    current: Option<u32>,
    view: &Entity<AssemblyView>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover) = (theme.muted_foreground, theme.secondary_hover);
    let base = h_flex().id(index).h(ROW).px_4().gap_4().whitespace_nowrap();
    let view = view.clone();
    match row {
        Row::Source { path, row, text } => {
            let place = ShowLine {
                path: path.clone(),
                row: *row,
            };
            base.cursor_pointer()
                .hover(|line| line.bg(hover))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .text_right()
                        .text_color(muted)
                        .child((row + 1).to_string()),
                )
                .child(div().font_weight(FontWeight::MEDIUM).child(text.clone()))
                .on_click(move |_, _, cx| {
                    view.update(cx, |_, cx| cx.emit(place.clone()));
                })
                .into_any_element()
        }
        Row::Instruction {
            address,
            code,
            name,
            arguments,
            target,
        } => {
            let here = current == Some(*address);
            let link = theme.link;
            let target = *target;
            base.when(here, |line| line.bg(theme.warning.opacity(0.18)))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .text_color(muted)
                        .child(format!("{address:08X}")),
                )
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .text_color(muted)
                        .child(code.clone()),
                )
                .child(div().w(px(72.)).flex_none().child(name.clone()))
                .child(
                    div()
                        .id("arguments")
                        .when(target.is_some(), |text| {
                            text.text_color(link).cursor_pointer()
                        })
                        .child(arguments.clone())
                        .on_click(move |_, window, cx| {
                            if let Some(target) = target {
                                view.update(cx, |view, cx| {
                                    view.go_to(format!("{target:#010x}"), window, cx);
                                });
                            }
                        }),
                )
                .into_any_element()
        }
    }
}

impl Render for AssemblyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if let Some(problem) = &self.problem {
            super::text_note(problem.clone(), cx)
        } else if self.rows.is_empty() {
            super::text_note(
                "The instructions appear when the program stops. A function can also be named \
                 above.",
                cx,
            )
        } else {
            self.lines(cx).into_any_element()
        };
        v_flex()
            .size_full()
            .child(self.bar(cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
