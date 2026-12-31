//! What happened when: interrupts, tasks, variables and messages on one axis,
//! from what the chip tells over its SWO pin.

use std::{
    collections::{BTreeMap, VecDeque},
    mem,
    ops::Range,
};

use api::{Lane, LaneKind, Point, Span};
use trace::Action;

/// The oldest ones are forgotten.
const MOST: usize = 200_000;
const MOST_MESSAGES: usize = 20_000;
/// More are not sent to a client at once, per lane.
const MOST_SENT: usize = 20_000;
/// A program can print without ever ending the line.
const LONGEST_LINE: usize = 200;
/// Packets that wait for their time.
const MOST_WAITING: usize = 4096;

/// Forgets the oldest ones, and knows until when.
struct Ring<T> {
    entries: VecDeque<T>,
    most: usize,
    forgotten: u64,
}

impl<T> Ring<T> {
    fn new(most: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            most,
            forgotten: 0,
        }
    }

    fn push(&mut self, entry: T, end: impl Fn(&T) -> u64) {
        if self.entries.len() == self.most
            && let Some(old) = self.entries.pop_front()
        {
            self.forgotten = end(&old);
        }
        self.entries.push_back(entry);
    }
}

struct Ran {
    number: u16,
    time: Range<u64>,
}

struct Message {
    port: u8,
    at: u64,
    text: String,
}

/// What has arrived so far, in cycles since the start.
pub(crate) struct Timeline {
    now: u64,
    /// Their time comes with a later packet.
    waiting: Vec<(u16, Action)>,
    /// Interrupts that have begun, the innermost one last.
    open: Vec<(u16, u64)>,
    ran: Ring<Ran>,
    /// Lines that have not ended, with the time of their first letter.
    lines: BTreeMap<u8, (Option<u64>, Vec<u8>)>,
    messages: Ring<Message>,
    /// The tasks by their address, each from its time on. `None` is not known.
    switches: Ring<(u64, Option<u32>)>,
    gaps: Ring<u64>,
}

/// The part of the time that a client wants to see.
pub(crate) struct View {
    pub time: Range<u64>,
    pub cycles_per_second: f64,
    /// Things closer together than this are shown as one.
    pub smallest: u64,
}

impl Timeline {
    /// `task` is the one that runs now.
    pub fn new(task: Option<u32>) -> Self {
        let mut switches = Ring::new(MOST);
        switches.entries.push_back((0, task));
        Self {
            now: 0,
            waiting: Vec::new(),
            open: Vec::new(),
            ran: Ring::new(MOST),
            lines: BTreeMap::new(),
            messages: Ring::new(MOST_MESSAGES),
            switches,
            gaps: Ring::new(MOST),
        }
    }

    pub fn exception(&mut self, number: u16, action: Action) {
        if self.waiting.len() < MOST_WAITING {
            self.waiting.push((number, action));
        }
    }

    pub fn text(&mut self, port: u8, bytes: &[u8]) {
        let (begin, line) = self.lines.entry(port).or_default();
        for &byte in bytes {
            if byte != b'\n' && byte != b'\r' {
                line.push(byte);
            }
            if (byte == b'\n' || line.len() >= LONGEST_LINE) && !line.is_empty() {
                let message = Message {
                    port,
                    // The time of this packet comes later, but it is near.
                    at: begin.take().unwrap_or(self.now),
                    text: String::from_utf8_lossy(&mem::take(line)).into_owned(),
                };
                self.messages.push(message, |old| old.at);
            }
        }
        if !line.is_empty() {
            begin.get_or_insert(self.now);
        }
    }

    /// The system chooses a task each time, often the same one again.
    pub fn task(&mut self, at: u64, task: u32) {
        self.switch(at, Some(task));
    }

    fn switch(&mut self, at: u64, task: Option<u32>) {
        let last = self.switches.entries.back();
        if last.is_none_or(|(_, last)| *last != task) {
            self.switches.push((at, task), |old| old.0);
        }
    }

    pub fn time(&mut self, now: u64) {
        self.now = now;
        for (number, action) in mem::take(&mut self.waiting) {
            match action {
                Action::Enter => self.open.push((number, now)),
                Action::Leave => {
                    if let Some(index) = self.open.iter().rposition(|(open, _)| *open == number) {
                        self.end(index + 1, now);
                        self.end(index, now);
                    }
                }
                // Those above it must have ended.
                Action::Resume => {
                    let index = self.open.iter().rposition(|(open, _)| *open == number);
                    self.end(index.map_or(0, |index| index + 1), now);
                }
            }
        }
    }

    /// Ends all interrupts from this place on.
    fn end(&mut self, index: usize, now: u64) {
        while self.open.len() > index
            && let Some((number, begin)) = self.open.pop()
        {
            let time = begin..now;
            self.ran.push(Ran { number, time }, |old| old.time.end);
        }
    }

    /// The end of what has begun can be among the lost packets.
    pub fn gap(&mut self) {
        self.waiting.clear();
        // How long these took is lost, which is not the same as very short.
        self.open.retain(|(_, begin)| *begin < self.now);
        self.end(0, self.now);
        // The choice of another task too.
        self.switch(self.now, None);
        self.gaps.push(self.now, |old| *old);
    }

    /// Before this, something is forgotten.
    pub fn oldest(&self) -> u64 {
        let rings = [
            self.ran.forgotten,
            self.messages.forgotten,
            self.switches.forgotten,
        ];
        rings.into_iter().max().unwrap_or(0)
    }

    pub fn numbers(&self) -> Vec<u16> {
        let ended = self.ran.entries.iter().map(|ran| ran.number);
        let mut numbers: Vec<_> = ended
            .chain(self.open.iter().map(|(number, _)| *number))
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    pub fn tasks(&self) -> Vec<u32> {
        let tasks = self.switches.entries.iter().filter_map(|(_, task)| *task);
        let mut tasks: Vec<_> = tasks.collect();
        tasks.sort_unstable();
        tasks.dedup();
        tasks
    }

    pub fn gaps(&self, view: &View) -> Vec<f64> {
        let gaps = self.gaps.entries.iter().copied();
        let mut last = None;
        let shown = gaps.filter(|at| view.time.contains(at)).filter(|at| {
            let near = last.is_some_and(|last| at - last < view.smallest);
            if !near {
                last = Some(*at);
            }
            !near
        });
        shown.map(|at| view.seconds(at)).take(MOST_SENT).collect()
    }

    pub fn interrupt(&self, number: u16, name: String, view: &View) -> Lane {
        let ended = self.ran.entries.iter().filter(|ran| ran.number == number);
        let open = self.open.iter().filter(|(open, _)| *open == number);
        let open = open.map(|(_, begin)| *begin..self.now);
        let mut times: Vec<_> = ended.map(|ran| ran.time.clone()).chain(open).collect();
        // An interrupt inside of another one ends first.
        times.sort_by_key(|time| time.start);
        view.lane(LaneKind::Interrupt, name, times.into_iter())
    }

    pub fn task_lane(&self, task: u32, name: String, view: &View) -> Lane {
        let entries = &self.switches.entries;
        let ends = entries.iter().skip(1).map(|(at, _)| *at);
        let times = entries.iter().zip(ends.chain([self.now]));
        let times = times.filter(|((_, one), _)| *one == Some(task));
        let times = times.map(|((begin, _), end)| *begin..end);
        view.lane(LaneKind::Task, name, times)
    }

    pub fn messages(&self, view: &View) -> Vec<Lane> {
        let entries = &self.messages.entries;
        let shown = || {
            let entries = entries.iter();
            entries.filter(|message| view.time.contains(&message.at))
        };
        let mut ports: Vec<_> = shown().map(|message| message.port).collect();
        ports.sort_unstable();
        ports.dedup();
        let lane = |port: u8| {
            let points = shown().filter(|message| message.port == port);
            let points = points.map(|message| Point {
                at: view.seconds(message.at),
                text: message.text.clone(),
                number: None,
            });
            let name = match port {
                0 => "Messages".to_owned(),
                port => format!("Messages {port}"),
            };
            Lane::of_points(LaneKind::Messages, name, last(points.collect()))
        };
        ports.into_iter().map(lane).collect()
    }
}

impl View {
    pub fn seconds(&self, cycles: u64) -> f64 {
        cycles as f64 / self.cycles_per_second
    }

    fn lane(&self, kind: LaneKind, name: String, times: impl Iterator<Item = Range<u64>>) -> Lane {
        let (mut count, mut busy) = (0, 0);
        let mut shown: Vec<Range<u64>> = Vec::new();
        for time in times {
            // One can be shorter than the unit of the time.
            let is_inside = match time.is_empty() {
                true => self.time.contains(&time.start),
                false => time.start < self.time.end && self.time.start < time.end,
            };
            if !is_inside {
                continue;
            }
            let time = time.start.max(self.time.start)..time.end.min(self.time.end);
            count += 1;
            busy += time.end - time.start;
            match shown.last_mut() {
                Some(last) if time.start.saturating_sub(last.end) < self.smallest => {
                    last.end = last.end.max(time.end);
                }
                _ => shown.push(time),
            }
        }
        let spans = shown.into_iter().map(|time| Span {
            start: self.seconds(time.start),
            end: self.seconds(time.end),
        });
        Lane {
            kind,
            name,
            count,
            busy: self.seconds(busy),
            spans: last(spans.collect()),
            points: Vec::new(),
        }
    }

    /// Keeps the smallest and the largest number of each part, so that short
    /// peaks stay visible.
    pub fn values(&self, name: String, points: Vec<(u64, Point)>) -> Lane {
        let count = points.len() as u32;
        let mut shown: Vec<(u64, Point)> = Vec::new();
        for (at, point) in points {
            let part = at / self.smallest.max(1);
            let from = shown.len().saturating_sub(2);
            let same = shown[from..]
                .iter()
                .filter(|(known, _)| *known == part)
                .count();
            let number = point.number.unwrap_or(0.0);
            let of = |index: usize| shown[index].1.number.unwrap_or(0.0);
            let end = shown.len();
            match same {
                2 if number < of(end - 2).min(of(end - 1))
                    || number > of(end - 2).max(of(end - 1)) =>
                {
                    // The one between the two others is not needed.
                    let (a, b) = (of(end - 2), of(end - 1));
                    let extends_low = number < a.min(b);
                    let drop = if (a < b) == extends_low {
                        end - 2
                    } else {
                        end - 1
                    };
                    shown.remove(drop);
                    shown.push((part, point));
                }
                2 => {}
                _ => shown.push((part, point)),
            }
        }
        let points = shown.into_iter().map(|(_, point)| point).collect();
        Lane {
            count,
            ..Lane::of_points(LaneKind::Variable, name, last(points))
        }
    }
}

fn last<T>(mut all: Vec<T>) -> Vec<T> {
    all.drain(..all.len().saturating_sub(MOST_SENT));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(smallest: u64) -> View {
        View {
            time: 0..1000,
            cycles_per_second: 1.0,
            smallest,
        }
    }

    fn spans(lane: &Lane) -> Vec<(f64, f64)> {
        lane.spans
            .iter()
            .map(|span| (span.start, span.end))
            .collect()
    }

    #[test]
    fn interrupts_inside_each_other_have_their_own_lanes() {
        let mut timeline = Timeline::new(None);
        for (number, action, at) in [
            (15, Action::Enter, 10),
            (44, Action::Enter, 20),
            (44, Action::Leave, 30),
            (15, Action::Resume, 30),
            (15, Action::Leave, 50),
            (15, Action::Enter, 60),
        ] {
            timeline.exception(number, action);
            timeline.time(at);
        }
        timeline.time(70);
        assert_eq!(timeline.numbers(), [15, 44]);
        let outer = timeline.interrupt(15, "SysTick".into(), &all(0));
        // The last one has not ended yet.
        assert_eq!(spans(&outer), [(10.0, 50.0), (60.0, 70.0)]);
        assert_eq!((outer.count, outer.busy), (2, 50.0));
        let inner = timeline.interrupt(44, "TIM2".into(), &all(0));
        assert_eq!(spans(&inner), [(20.0, 30.0)]);
        // Too close to be seen apart, but counted.
        let near = timeline.interrupt(15, "SysTick".into(), &all(20));
        assert_eq!((spans(&near), near.count), (vec![(10.0, 70.0)], 2));
    }

    #[test]
    fn a_lost_end_does_not_make_an_interrupt_endless() {
        let mut timeline = Timeline::new(None);
        timeline.exception(20, Action::Enter);
        timeline.time(10);
        timeline.exception(0, Action::Resume);
        timeline.time(15);
        timeline.exception(21, Action::Enter);
        timeline.time(20);
        timeline.gap();
        timeline.time(500);
        assert_eq!(
            spans(&timeline.interrupt(20, String::new(), &all(0))),
            [(10.0, 15.0)]
        );
        assert_eq!(spans(&timeline.interrupt(21, String::new(), &all(0))), []);
        assert_eq!(timeline.gaps(&all(0)), [20.0]);
    }

    #[test]
    fn tasks_follow_each_other() {
        let mut timeline = Timeline::new(Some(1));
        for (at, task) in [(10, 2), (20, 2), (30, 1)] {
            timeline.task(at, task);
        }
        timeline.time(50);
        // Another task could run now.
        timeline.gap();
        timeline.time(60);
        let first = timeline.task_lane(1, "idle".into(), &all(0));
        assert_eq!(spans(&first), [(0.0, 10.0), (30.0, 50.0)]);
        let part = View {
            time: 15..25,
            ..all(0)
        };
        assert_eq!(
            spans(&timeline.task_lane(2, String::new(), &part)),
            [(15.0, 25.0)]
        );
    }

    #[test]
    fn a_message_has_the_time_of_its_first_letter() {
        let mut timeline = Timeline::new(None);
        timeline.time(5);
        timeline.text(0, b"on");
        timeline.time(8);
        timeline.text(0, b"e\r\ntwo\n");
        timeline.text(3, b"no end");
        let lanes = timeline.messages(&all(0));
        assert_eq!(lanes.len(), 1);
        let points = lanes[0].points.iter();
        let points: Vec<_> = points.map(|one| (one.at, one.text.as_str())).collect();
        assert_eq!(points, [(5.0, "one"), (8.0, "two")]);
    }

    #[test]
    fn short_peaks_of_a_variable_stay() {
        let numbers = [1.0, 2.0, 9.0, 3.0, 0.0, 4.0];
        let points = numbers.iter().enumerate().map(|(at, number)| {
            let point = Point {
                at: at as f64,
                text: String::new(),
                number: Some(*number),
            };
            (at as u64, point)
        });
        let lane = all(100).values("x".into(), points.collect());
        let numbers: Vec<_> = lane.points.iter().filter_map(|one| one.number).collect();
        assert_eq!((numbers, lane.count), (vec![9.0, 0.0], 6));
    }
}
