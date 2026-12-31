//! Interrupts, tasks, variables and messages of the running program on one
//! axis of time, as the chip tells them over its SWO pin.

use std::{ops::Range, time::Duration};

use api::{GetTimeline, Lane, LaneKind, StartTimeline, StopTiming, Timeline};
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
    accesses::names,
    mono,
    session::{Session, ask},
    text_note,
};

const REFRESH: Duration = Duration::from_millis(250);
const LANE_HEIGHT: f32 = 26.;
const NAMES_WIDTH: f32 = 200.;
/// Parts of the time that are told apart, about one for each pixel.
const PARTS: u32 = 2000;
const LENGTHS: [(f64, &str); 5] = [
    (0.001, "1 ms"),
    (0.01, "10 ms"),
    (0.1, "100 ms"),
    (1.0, "1 s"),
    (10.0, "10 s"),
];

pub struct TimelineView {
    session: Entity<Session>,
    input: Entity<InputState>,
    timeline: Timeline,
    /// Seconds that are visible.
    length: f64,
    /// The end of the visible part. Follows the program without it.
    end: Option<f64>,
    /// Where the mouse is: the lane, and the part of the width.
    pointer: Option<(usize, f32)>,
    problem: Option<String>,
    visible: bool,
    refresh: Task<()>,
}

impl TimelineView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |this, session, cx| {
            if !session.read(cx).state().is_connected() && this.timeline.active {
                // The picture stays, but no more will come.
                this.timeline.active = false;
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
            timeline: Timeline::default(),
            length: 0.1,
            end: None,
            pointer: None,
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
        let request = GetTimeline {
            end: self.end,
            seconds: self.length,
            parts: PARTS,
        };
        ask(
            &self.session,
            request,
            |this: &mut Self, result, cx| match result {
                Ok(timeline) => this.show(timeline, cx),
                Err(failure) => this.problem = Some(failure.message),
            },
            cx,
        );
    }

    pub fn show(&mut self, timeline: Timeline, cx: &mut Context<Self>) {
        self.timeline = timeline;
        if self.timeline.active {
            self.refresh = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REFRESH).await;
                this.update(cx, |this, cx| this.read(cx)).ok();
            });
        }
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let expressions = names(&self.input.read(cx).value());
        self.record(expressions, cx);
    }

    pub fn record(&mut self, expressions: Vec<String>, cx: &mut Context<Self>) {
        self.problem = None;
        self.end = None;
        ask(
            &self.session,
            StartTimeline { expressions },
            Self::answered,
            cx,
        );
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        ask(&self.session, StopTiming {}, Self::answered, cx);
    }

    fn answered(&mut self, result: Result<(), api::Failure>, cx: &mut Context<Self>) {
        self.problem = result.err().map(|failure| failure.message);
        self.read(cx);
        cx.notify();
    }

    #[cfg(feature = "measure")]
    pub fn received(&self) -> f64 {
        self.timeline.seconds
    }

    pub fn set_length(&mut self, length: f64, cx: &mut Context<Self>) {
        // The middle stays where it is.
        self.end = self.end.map(|end| end + (length - self.length) / 2.0);
        self.length = length;
        self.read(cx);
        cx.notify();
    }

    /// Moves by a part of the width. At the newest end it follows again.
    fn scroll(&mut self, part: f64, cx: &mut Context<Self>) {
        let end = self.end.unwrap_or(self.timeline.end);
        self.end = moved(end, part * self.length, self.length, self.timeline.seconds);
        self.read(cx);
        cx.notify();
    }

    fn bar(&self, connected: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = self.timeline.active;
        let lengths = LENGTHS.map(|(length, name)| {
            Button::new(name)
                .ghost()
                .xsmall()
                .label(name)
                .selected(self.length == length)
                .on_click(cx.listener(move |this, _, _, cx| this.set_length(length, cx)))
        });
        let button = Button::new("record")
            .xsmall()
            .label(if active { "Stop" } else { "Record" });
        let text = self.under_pointer().unwrap_or_else(|| self.facts());
        h_flex()
            .px_4()
            .gap_3()
            .child(
                div()
                    .w(px(220.))
                    .child(Input::new(&self.input).small().font_family(mono(cx))),
            )
            .when(connected, |bar| {
                bar.child(button.on_click(cx.listener(move |this, _, _, cx| {
                    if active {
                        this.stop(cx)
                    } else {
                        this.start(cx)
                    }
                })))
            })
            .child(h_flex().gap_1().children(lengths))
            .child(
                Button::new("follow")
                    .ghost()
                    .xsmall()
                    .label("Newest")
                    .disabled(self.end.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.end = None;
                        this.read(cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
    }

    fn facts(&self) -> String {
        let timeline = &self.timeline;
        if timeline.lanes.is_empty() {
            return String::new();
        }
        let mut facts = format!(
            "{:.3} to {:.3} s of {:.1} s",
            timeline.start, timeline.end, timeline.seconds
        );
        if timeline.lost > 0 {
            facts += &format!(" · {} gaps, some events are missing", timeline.lost);
        }
        if timeline.start < timeline.oldest {
            facts += " · older events are forgotten";
        }
        facts
    }

    fn under_pointer(&self) -> Option<String> {
        let (index, part) = self.pointer?;
        let lane = self.timeline.lanes.get(index)?;
        let length = self.timeline.end - self.timeline.start;
        let at = self.timeline.start + length * f64::from(part);
        Some(describe(lane, at, length / 200.0, self.timeline.step))
    }

    fn lane(&self, index: usize, lane: &Lane, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let color = match lane.kind {
            LaneKind::Interrupt => theme.chart_1,
            LaneKind::Task => theme.chart_2,
            LaneKind::Variable => theme.chart_3,
            LaneKind::Messages => theme.primary,
        };
        let time = self.timeline.start..self.timeline.end;
        let picture = Picture::new(lane, &time, &self.timeline.gaps, color, theme.warning);
        let view = cx.entity();
        h_flex()
            .h(px(LANE_HEIGHT))
            .flex_none()
            .border_b_1()
            .border_color(theme.border.opacity(0.5))
            .child(
                h_flex()
                    .w(px(NAMES_WIDTH))
                    .flex_none()
                    .px_4()
                    .gap_2()
                    .child(div().flex_1().truncate().child(lane.name.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.muted_foreground)
                            .child(amount(lane, time.end - time.start)),
                    ),
            )
            .child(
                div().flex_1().h_full().child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            picture.paint(bounds, window);
                            window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                                let inside = bounds.contains(&event.position);
                                let x = (event.position.x - bounds.left()) / bounds.size.width;
                                view.update(cx, |this, cx| this.point(index, inside, x, cx));
                            });
                        },
                    )
                    .size_full(),
                ),
            )
            .into_any_element()
    }

    fn point(&mut self, index: usize, inside: bool, part: f32, cx: &mut Context<Self>) {
        let here = self.pointer.is_some_and(|(lane, _)| lane == index);
        let pointer = match inside {
            true => Some((index, part)),
            false if here => None,
            false => self.pointer,
        };
        if pointer != self.pointer {
            self.pointer = pointer;
            cx.notify();
        }
    }

    fn lanes(&self, cx: &mut Context<Self>) -> AnyElement {
        let lanes = self.timeline.lanes.iter().enumerate();
        let lanes: Vec<_> = lanes
            .map(|(index, lane)| self.lane(index, lane, cx))
            .collect();
        v_flex()
            .id("timeline")
            .size_full()
            .overflow_y_scroll()
            .font_family(mono(cx))
            .text_size(px(12.5))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                let width = window.viewport_size().width.as_f32().max(1.0);
                // Up and down moves the list.
                if delta.x.abs() > delta.y.abs() {
                    this.scroll(-f64::from(delta.x.as_f32() / width), cx);
                    cx.stop_propagation();
                }
            }))
            .children(lanes)
            .into_any_element()
    }
}

/// The new end of the visible part, or `None` at the newest end.
fn moved(end: f64, by: f64, length: f64, newest: f64) -> Option<f64> {
    let end = (end + by).max(length);
    (end < newest).then_some(end)
}

/// How much of the time, or how often.
fn amount(lane: &Lane, length: f64) -> String {
    match lane.kind {
        LaneKind::Interrupt | LaneKind::Task if length > 0.0 => {
            format!("{:.1} %", lane.busy / length * 100.0)
        }
        _ => format!("{}x", lane.count),
    }
}

/// What is at a time, or not further away than `near`.
///
/// `step` is the shortest time that the chip tells.
fn describe(lane: &Lane, at: f64, near: f64, step: f64) -> String {
    let distance = |span: &api::Span| (span.start - at).max(at - span.end).max(0.0);
    let span = lane
        .spans
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .filter(|span| distance(span) <= near);
    // A variable keeps its value until the next one.
    let point = match lane.kind {
        LaneKind::Variable => lane.points.iter().rev().find(|point| point.at <= at),
        _ => {
            let distance = |point: &api::Point| (point.at - at).abs();
            let nearest = lane.points.iter();
            nearest
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .filter(|point| distance(point) <= near * 4.0)
        }
    };
    let name = &lane.name;
    match (span, point) {
        (Some(span), _) => {
            let length = match span.end - span.start {
                0.0 => format!("less than {}", duration(step)),
                length => duration(length),
            };
            format!("{name}: from {:.6} s, for {length}", span.start)
        }
        (_, Some(point)) => format!("{name}: {} at {:.6} s", point.text, point.at),
        _ => format!("{name}: {at:.6} s"),
    }
}

fn duration(seconds: f64) -> String {
    match seconds {
        1.0.. => format!("{seconds:.2} s"),
        0.001.. => format!("{:.2} ms", seconds * 1e3),
        0.000_001.. => format!("{:.1} µs", seconds * 1e6),
        _ => format!("{:.2} µs", seconds * 1e6),
    }
}

/// One lane, with places as parts of the width and the height.
struct Picture {
    spans: Vec<Range<f32>>,
    marks: Vec<f32>,
    /// The values of a variable, from bottom to top.
    line: Vec<(f32, f32)>,
    gaps: Vec<f32>,
    color: Hsla,
    gap_color: Hsla,
}

impl Picture {
    fn new(lane: &Lane, time: &Range<f64>, gaps: &[f64], color: Hsla, gap_color: Hsla) -> Self {
        let length = (time.end - time.start).max(f64::EPSILON);
        let part = |at: f64| ((at - time.start) / length) as f32;
        let numbers = || lane.points.iter().filter_map(|point| point.number);
        let low = numbers().fold(f64::MAX, f64::min);
        let high = numbers().fold(f64::MIN, f64::max);
        let height = |number: f64| match high > low {
            true => ((number - low) / (high - low)) as f32,
            false => 0.5,
        };
        let line = lane.points.iter();
        let line = line.filter_map(|point| Some((part(point.at), height(point.number?))));
        let is_messages = lane.kind == LaneKind::Messages;
        Self {
            spans: lane
                .spans
                .iter()
                .map(|span| part(span.start)..part(span.end))
                .collect(),
            marks: lane
                .points
                .iter()
                .filter(|_| is_messages)
                .map(|point| part(point.at))
                .collect(),
            line: line.collect(),
            gaps: gaps.iter().map(|at| part(*at)).collect(),
            color,
            gap_color,
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let width = bounds.size.width;
        let inner = bounds.size.height - px(8.);
        let top = bounds.top() + px(4.);
        let mut block = |from: f32, wide: Pixels, top: Pixels, high: Pixels, color: Hsla| {
            let origin = point(bounds.left() + width * from, top);
            window.paint_quad(fill(Bounds::new(origin, size(wide, high)), color));
        };
        for gap in &self.gaps {
            block(
                *gap,
                px(1.),
                bounds.top(),
                bounds.size.height,
                self.gap_color.opacity(0.35),
            );
        }
        for span in &self.spans {
            // Short ones must be visible too.
            let wide = (width * (span.end - span.start)).max(px(1.));
            block(span.start, wide, top, inner, self.color);
        }
        for mark in &self.marks {
            block(*mark, px(2.), top, inner, self.color);
        }
        self.paint_line(bounds.left(), width, top, inner, window);
    }

    /// Steps, because the variable keeps its value until the next one.
    fn paint_line(
        &self,
        left: Pixels,
        width: Pixels,
        top: Pixels,
        inner: Pixels,
        window: &mut Window,
    ) {
        let place = |(x, y): (f32, f32)| point(left + width * x, top + inner * (1.0 - y));
        let Some(first) = self.line.first() else {
            return;
        };
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(place(*first));
        let mut last = *first;
        for next in self.line.iter().skip(1).copied().chain([(1.0, f32::NAN)]) {
            path.line_to(place((next.0, last.1)));
            if next.1.is_nan() {
                break;
            }
            path.line_to(place(next));
            last = next;
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, self.color);
        }
    }
}

impl Render for TimelineView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let connected = self.session.read(cx).state().is_connected();
        let content = match &self.problem {
            Some(problem) => text_note(problem.clone(), cx),
            None if !self.timeline.lanes.is_empty() => self.lanes(cx),
            None if self.timeline.active => text_note(
                "Nothing has arrived yet. The program must run, and the SWO pin of the chip must \
                 be connected to the probe.",
                cx,
            ),
            None => text_note(
                "Record shows when interrupts, tasks, messages and changes of variables happen \
                 while the program runs.",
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
    use api::{Lane, LaneKind, Point, Span};
    use gpui_kit::black;

    use super::{Picture, amount, describe, moved};

    fn interrupt() -> Lane {
        Lane {
            kind: LaneKind::Interrupt,
            name: "TIM2".into(),
            count: 2,
            busy: 0.25,
            spans: vec![
                Span {
                    start: 1.0,
                    end: 1.000004,
                },
                Span {
                    start: 1.5,
                    end: 1.7,
                },
            ],
            points: Vec::new(),
        }
    }

    fn variable() -> Lane {
        let point = |at, number: f64| Point {
            at,
            text: number.to_string(),
            number: Some(number),
        };
        let points = vec![point(1.0, -5.0), point(1.5, 15.0)];
        Lane::of_points(LaneKind::Variable, "x".into(), points)
    }

    #[test]
    fn tells_what_is_under_the_mouse() {
        let lane = interrupt();
        assert_eq!(
            describe(&lane, 1.001, 0.01, 1e-6),
            "TIM2: from 1.000000 s, for 4.0 µs"
        );
        assert_eq!(describe(&lane, 1.2, 0.01, 1e-6), "TIM2: 1.200000 s");
        let mut short = interrupt();
        short.spans[0].end = 1.0;
        assert_eq!(
            describe(&short, 1.001, 0.01, 0.76e-6),
            "TIM2: from 1.000000 s, for less than 0.76 µs"
        );
        // The value stays until the next one.
        assert_eq!(
            describe(&variable(), 1.4, 0.01, 1e-6),
            "x: -5 at 1.000000 s"
        );
        assert_eq!(amount(&lane, 1.0), "25.0 %");
        assert_eq!(amount(&variable(), 1.0), "2x");
    }

    #[test]
    fn places_events_in_the_width() {
        let picture = Picture::new(&interrupt(), &(1.0..2.0), &[1.25], black(), black());
        assert_eq!((picture.spans[1].start, picture.gaps[0]), (0.5, 0.25));
        let picture = Picture::new(&variable(), &(1.0..2.0), &[], black(), black());
        assert_eq!(picture.line, [(0.0, 0.0), (0.5, 1.0)]);
        assert!(picture.marks.is_empty());
    }

    #[test]
    fn follows_the_program_only_at_the_newest_end() {
        assert_eq!(moved(5.0, -1.0, 0.5, 5.0), Some(4.0));
        assert_eq!(moved(4.0, 2.0, 0.5, 5.0), None);
        // Nothing is before the start.
        assert_eq!(moved(1.0, -3.0, 0.5, 5.0), Some(0.5));
    }
}
