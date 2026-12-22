//! Every access of the running program to some variables, as the chip tells
//! them over its SWO pin.

use std::time::Duration;

use api::{Access, AccessEntry, AccessLog, GetAccesses, StartAccesses, StopTiming};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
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
    text_note,
};
use crate::palette::file_name;

const REFRESH: Duration = Duration::from_millis(500);
/// More are not useful to read. The command line shows as many as wanted.
const SHOWN: u32 = 200;
const KINDS: [(Access, &str); 3] = [
    (Access::Write, "Writes"),
    (Access::Read, "Reads"),
    (Access::Any, "Both"),
];

pub struct AccessesView {
    session: Entity<Session>,
    input: Entity<InputState>,
    kind: Access,
    log: AccessLog,
    problem: Option<String>,
    visible: bool,
    refresh: Task<()>,
}

impl EventEmitter<ShowLine> for AccessesView {}

impl AccessesView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |this, session, cx| {
            if !session.read(cx).state().is_connected() && this.log.active {
                // The entries stay, but no more will come.
                this.log.active = false;
                cx.notify();
            }
        })
        .detach();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Variables, with commas"));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.start(cx);
            }
        })
        .detach();
        Self {
            session,
            input,
            kind: Access::Write,
            log: AccessLog::default(),
            problem: None,
            visible: false,
            refresh: Task::ready(()),
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            self.read(cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if !self.visible || !self.session.read(cx).state().is_connected() {
            return;
        }
        ask(
            &self.session,
            GetAccesses { most: SHOWN },
            |this: &mut Self, result, cx| {
                if let Ok(log) = result {
                    this.show(log, cx);
                }
            },
            cx,
        );
    }

    pub fn show(&mut self, log: AccessLog, cx: &mut Context<Self>) {
        self.log = log;
        if self.log.active {
            self.refresh = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REFRESH).await;
                this.update(cx, |this, cx| this.read(cx)).ok();
            });
        }
        cx.notify();
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        let expressions = names(&self.input.read(cx).value());
        self.record(expressions, cx);
    }

    pub fn record(&mut self, expressions: Vec<String>, cx: &mut Context<Self>) {
        self.problem = None;
        let request = StartAccesses {
            expressions,
            access: self.kind,
        };
        ask(&self.session, request, Self::answered, cx);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        ask(&self.session, StopTiming {}, Self::answered, cx);
    }

    fn answered(&mut self, result: Result<(), api::Failure>, cx: &mut Context<Self>) {
        self.problem = result.err().map(|failure| failure.message);
        self.read(cx);
        cx.notify();
    }

    fn bar(&self, connected: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = self.log.active;
        let kinds = KINDS.map(|(kind, name)| {
            let button = Button::new(name).ghost().xsmall().label(name);
            button
                .selected(self.kind == kind)
                .disabled(active)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.kind = kind;
                    cx.notify();
                }))
        });
        let button = Button::new("record")
            .xsmall()
            .label(if active { "Stop" } else { "Record" });
        h_flex()
            .px_4()
            .gap_3()
            .child(
                div()
                    .w(px(280.))
                    .child(Input::new(&self.input).small().font_family(mono(cx))),
            )
            .child(h_flex().gap_1().children(kinds))
            .when(connected, |bar| {
                bar.child(button.on_click(cx.listener(move |this, _, _, cx| {
                    if active {
                        this.stop(cx)
                    } else {
                        this.start(cx)
                    }
                })))
            })
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(facts(&self.log)),
            )
    }

    fn entry(
        &self,
        index: usize,
        entry: &AccessEntry,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().secondary_hover;
        let place = entry.location.as_ref();
        let place = place.map(|place| format!("{}:{}", file_name(&place.file), place.line));
        let cell = |width: f32| div().w(px(width)).flex_none().truncate();
        h_flex()
            .id(("access", index))
            .h(px(24.))
            .flex_none()
            .px_4()
            .gap_4()
            .child(
                cell(96.)
                    .text_right()
                    .text_color(muted)
                    .child(format!("{:.3} ms", entry.seconds * 1000.0)),
            )
            .child(cell(180.).child(entry.variable.clone()))
            .child(
                cell(44.)
                    .text_color(muted)
                    .child(if entry.written { "write" } else { "read" }),
            )
            .child(cell(140.).child(entry.value.clone()))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(entry.function.clone().unwrap_or_default()),
            )
            .children(place.map(|place| div().flex_none().text_color(muted).child(place)))
            .when_some(entry.location.clone(), |row, location| {
                row.cursor_pointer()
                    .hover(|row| row.bg(hover))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ShowLine {
                            path: location.file.clone(),
                            row: location.line.saturating_sub(1) as usize,
                        });
                    }))
            })
    }

    /// The newest one first, so that it is always in view.
    fn entries(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.log.entries.iter().rev().enumerate();
        let rows: Vec<_> = entries
            .map(|(index, entry)| self.entry(index, entry, cx).into_any_element())
            .collect();
        v_flex()
            .id("accesses")
            .size_full()
            .overflow_y_scroll()
            .font_family(mono(cx))
            .text_size(px(12.5))
            .children(rows)
            .into_any_element()
    }
}

/// Commas inside of brackets belong to an expression.
pub(super) fn names(text: &str) -> Vec<String> {
    let mut depth = 0;
    let parts = text.split(|letter| {
        match letter {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        letter == ',' && depth <= 0
    });
    let parts = parts.map(|part| part.trim().to_owned());
    parts.filter(|part| !part.is_empty()).collect()
}

fn facts(log: &AccessLog) -> String {
    let mut facts: Vec<_> = log
        .variables
        .iter()
        .map(|one| {
            let count = one.reads + one.writes;
            format!("{} {count} times", one.expression)
        })
        .collect();
    if !facts.is_empty() {
        facts.push(format!("{:.1} s", log.seconds));
    }
    if log.lost > 0 {
        facts.push(format!("{} gaps, some accesses are missing", log.lost));
    }
    facts.join(" · ")
}

impl Render for AccessesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.session.read(cx).state().is_connected();
        let content = match &self.problem {
            Some(problem) => text_note(problem.clone(), cx),
            None if !self.log.entries.is_empty() => self.entries(cx),
            None if self.log.active => text_note(
                "No access has arrived yet. The program must run, and the SWO pin of the chip \
                 must be connected to the probe.",
                cx,
            ),
            None => text_note(
                "Record shows when the running program uses up to four variables, with each \
                 value. For writes it also shows the line that did it.",
                cx,
            ),
        };
        v_flex()
            .size_full()
            .gap_2()
            .child(self.bar(connected, cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}

#[cfg(test)]
mod tests {
    use api::AccessLog;

    use super::{facts, names};

    #[test]
    fn separates_variables_by_commas() {
        assert_eq!(names(" a.b, c[1] ,"), ["a.b", "c[1]"]);
        assert_eq!(names("max(a, b), c"), ["max(a, b)", "c"]);
        assert!(names(" ").is_empty());
    }

    #[test]
    fn tells_what_is_missing() {
        let log = AccessLog {
            seconds: 1.5,
            lost: 2,
            variables: vec![api::LoggedVariable {
                expression: "total".into(),
                reads: 1,
                writes: 2,
            }],
            ..AccessLog::default()
        };
        assert_eq!(
            facts(&log),
            "total 3 times · 1.5 s · 2 gaps, some accesses are missing"
        );
    }
}
