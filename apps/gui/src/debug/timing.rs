//! Where the time goes: functions, sleep and interrupts, as the chip tells
//! them over its SWO pin.

use std::time::Duration;

use api::{FunctionTime, GetTiming, InterruptTime, StartTiming, StopTiming, Timing};
use gpui_kit::{
    component::{ActiveTheme as _, Sizable as _, button::Button, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};

use super::{
    inspector::ShowLine,
    mono,
    session::{Session, ask},
    text_note,
};
use crate::palette::file_name;

const REFRESH: Duration = Duration::from_millis(500);
const NUMBER_WIDTH: f32 = 76.;
const BAR_WIDTH: f32 = 90.;

pub struct TimingView {
    session: Entity<Session>,
    timing: Timing,
    problem: Option<String>,
    visible: bool,
    refresh: Task<()>,
}

impl EventEmitter<ShowLine> for TimingView {}

impl TimingView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |this, session, cx| {
            if !session.read(cx).state().is_connected() && this.timing.active {
                // The numbers stay, but no more will come.
                this.timing.active = false;
                cx.notify();
            }
        })
        .detach();
        Self {
            session,
            timing: Timing::default(),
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
            GetTiming {},
            |this: &mut Self, result, cx| {
                if let Ok(timing) = result {
                    this.show(timing, cx);
                }
            },
            cx,
        );
    }

    pub fn show(&mut self, timing: Timing, cx: &mut Context<Self>) {
        self.timing = timing;
        if self.timing.active {
            self.refresh = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REFRESH).await;
                this.update(cx, |this, cx| this.read(cx)).ok();
            });
        }
        cx.notify();
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        ask(&self.session, StartTiming {}, Self::answered, cx);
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
        let active = self.timing.active;
        let mut facts = Vec::new();
        if self.timing.samples > 0 {
            facts.push(format!("{:.1} s", self.timing.seconds));
            facts.push(format!(
                "{} MHz",
                f64::from(self.timing.core_clock_hz) / 1e6
            ));
            facts.push(format!("{} samples", self.timing.samples));
        }
        if self.timing.lost > 0 {
            facts.push(format!(
                "{} gaps, some interrupts are missing",
                self.timing.lost
            ));
        }
        let button = Button::new("timing")
            .xsmall()
            .label(if active { "Stop" } else { "Start" });
        h_flex()
            .px_4()
            .gap_3()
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
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(facts.join(" · ")),
            )
    }

    fn function(
        &self,
        index: usize,
        function: &FunctionTime,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let place = function.location.as_ref();
        let place = place.map(|place| format!("{}:{}", file_name(&place.file), place.line));
        let location = function.location.clone();
        let hover = cx.theme().secondary_hover;
        h_flex()
            .id(("function", index))
            .h(px(26.))
            .flex_none()
            .px_4()
            .gap_4()
            .child(share(function.share, cx))
            .child(div().flex_1().truncate().child(function.name.clone()))
            .children(place.map(|place| {
                div()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(place)
            }))
            .when_some(location, |row, location| {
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

    fn functions(&self, cx: &mut Context<Self>) -> AnyElement {
        let sleep = FunctionTime {
            name: "Asleep".into(),
            location: None,
            share: self.timing.sleep,
        };
        let shown = (sleep.share > 0.0).then_some(&sleep);
        let rows = shown.into_iter().chain(&self.timing.functions);
        let rows = rows
            .enumerate()
            .map(|(index, one)| self.function(index, one, cx).into_any_element());
        let rows: Vec<_> = rows.collect();
        list("functions", head("Functions", &[], cx), rows, cx)
    }

    fn interrupts(&self, cx: &App) -> AnyElement {
        let titles = ["share", "per second", "average", "longest"];
        let rows = self
            .timing
            .interrupts
            .iter()
            .map(|one| interrupt(one, cx).into_any_element());
        let rows: Vec<_> = rows.collect();
        list("interrupts", head("Interrupts", &titles, cx), rows, cx)
    }
}

fn list(id: &'static str, head: impl IntoElement, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(head)
        .child(
            v_flex()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .font_family(mono(cx))
                .text_size(px(12.5))
                .children(rows),
        )
        .into_any_element()
}

fn head(name: &'static str, titles: &[&'static str], cx: &App) -> impl IntoElement + use<> {
    let titles: Vec<_> = titles.iter().map(|title| number((*title).into())).collect();
    h_flex()
        .h(px(26.))
        .flex_none()
        .px_4()
        .gap_4()
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(div().flex_1().child(name))
        .children(titles)
}

fn number(text: String) -> Div {
    div()
        .w(px(NUMBER_WIDTH))
        .flex_none()
        .text_right()
        .child(text)
}

fn interrupt(interrupt: &InterruptTime, cx: &App) -> impl IntoElement + use<> {
    let times = [interrupt.average_us, interrupt.longest_us];
    h_flex()
        .h(px(26.))
        .flex_none()
        .px_4()
        .gap_4()
        .child(div().flex_1().truncate().child(interrupt.name.clone()))
        .child(number(percent(interrupt.share)))
        .child(number(format!("{:.0}", interrupt.per_second)))
        .children(times.map(|time| number(time_text(time)).text_color(cx.theme().muted_foreground)))
}

fn time_text(us: f32) -> String {
    match us {
        1000.0.. => format!("{:.2} ms", us / 1000.0),
        100.0.. => format!("{us:.0} µs"),
        _ => format!("{us:.1} µs"),
    }
}

fn percent(part: f32) -> String {
    format!("{:.1} %", part * 100.0)
}

/// A part of the whole as a bar with its number.
fn share(part: f32, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .flex_none()
        .gap_3()
        .child(
            div()
                .w(px(BAR_WIDTH))
                .h(px(4.))
                .rounded(px(2.))
                .bg(theme.border)
                .child(
                    div()
                        .h_full()
                        .rounded(px(2.))
                        .bg(theme.primary)
                        .w(relative(part.clamp(0.0, 1.0))),
                ),
        )
        .child(div().w(px(52.)).text_right().child(percent(part)))
}

impl Render for TimingView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.session.read(cx).state().is_connected();
        let has_content = self.timing.samples > 0 || !self.timing.interrupts.is_empty();
        let content = match &self.problem {
            Some(problem) => text_note(problem.clone(), cx),
            None if has_content => h_flex()
                .size_full()
                .items_start()
                .child(self.functions(cx))
                .child(self.interrupts(cx))
                .into_any_element(),
            None if self.timing.active => text_note(
                "Nothing has arrived yet. The program must run, and the SWO pin of the chip must \
                 be connected to the probe.",
                cx,
            ),
            None => text_note(
                "Start shows which functions and interrupts need the time while the program runs.",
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
    use super::time_text;

    #[test]
    fn times_have_a_fitting_unit() {
        assert_eq!(time_text(3.24), "3.2 µs");
        assert_eq!(time_text(250.4), "250 µs");
        assert_eq!(time_text(1234.0), "1.23 ms");
    }
}
