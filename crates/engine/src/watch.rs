//! Live Watch: reads variables again and again while the program runs.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use api::{Format, Sample, Samples, Watched};
use symbols::{Place, Program};

use crate::core::Core;

/// Points are sent together, which costs less than one message for each.
const SEND_EVERY: Duration = Duration::from_millis(33);
/// Text is for people, who cannot read faster.
const TEXT_EVERY: Duration = Duration::from_millis(100);
/// Reading a gap is faster than a second request to the probe.
const GAP: u32 = 64;
const HIGHEST_RATE: u32 = 10_000;
/// A computer wakes up a little late each time, and catches up on that.
const LATE: Duration = Duration::from_millis(3);

pub(crate) struct Watch {
    expressions: Vec<String>,
    format: Format,
    period: Duration,
    next: Instant,
    last_sent: Instant,
    last_text: Option<Instant>,
    points: Vec<Sample>,
    /// Moments of the last samples, for the rate.
    moments: VecDeque<Instant>,
    /// Where the variables are, as long as the program stays the same.
    places: Option<Vec<Option<Place>>>,
}

/// When the next sample is due. A slow probe must not collect a debt of samples.
fn following(due: Instant, period: Duration, now: Instant) -> Instant {
    (due + period).max(now.checked_sub(LATE).unwrap_or(now))
}

impl Watch {
    pub fn new(expressions: Vec<String>, rate: u32, format: Format) -> Self {
        let now = Instant::now();
        Self {
            expressions,
            format,
            period: Duration::from_secs(1) / rate.clamp(1, HIGHEST_RATE),
            next: now,
            last_sent: now,
            last_text: None,
            points: Vec::new(),
            moments: VecDeque::new(),
            places: None,
        }
    }

    /// The program is another one now.
    pub fn forget_places(&mut self) {
        self.places = None;
    }

    pub fn next(&self) -> Instant {
        self.next
    }

    /// The program needs the time until then for itself.
    pub fn wait_until(&mut self, time: Instant) {
        self.next = self.next.max(time);
    }

    /// Takes a sample if it is time. Returns what to send, if it is enough.
    pub fn tick(&mut self, program: &Program, core: &mut Core, start: Instant) -> Option<Samples> {
        let now = Instant::now();
        if now < self.next {
            return None;
        }
        self.next = following(self.next, self.period, now);
        let values = core.glance(|core| self.numbers(program, core));
        self.points.push(Sample {
            time: start.elapsed().as_secs_f64(),
            values,
        });
        self.moments.push_back(now);
        while self.moments.len() > 2
            && self
                .moments
                .front()
                .is_some_and(|first| now - *first > Duration::from_secs(1))
        {
            self.moments.pop_front();
        }
        if now - self.last_sent < SEND_EVERY && self.period < SEND_EVERY {
            return None;
        }
        let mut texts = Vec::new();
        let with_text = self.last_text.is_none_or(|last| now - last >= TEXT_EVERY);
        if with_text {
            self.last_text = Some(now);
            texts = core.glance(|core| self.texts(program, core, None));
        }
        if core.first_slept(self.last_sent) {
            for point in &mut self.points {
                point.values.fill(None);
            }
            if with_text {
                texts = self.texts(program, core, None);
            }
        }
        self.last_sent = now;
        Some(Samples {
            rate: self.rate(),
            points: std::mem::take(&mut self.points),
            values: texts,
        })
    }

    /// The values while the program stands still.
    pub fn halted(
        &mut self,
        program: &Program,
        core: &mut Core,
        frame: Option<&symbols::Frame>,
    ) -> Samples {
        self.last_text = None;
        self.moments.clear();
        Samples {
            rate: 0.0,
            points: std::mem::take(&mut self.points),
            values: self.texts(program, core, frame),
        }
    }

    fn rate(&self) -> f32 {
        match (self.moments.front(), self.moments.back()) {
            (Some(first), Some(last)) if last > first => {
                (self.moments.len() - 1) as f32 / (*last - *first).as_secs_f32()
            }
            _ => 0.0,
        }
    }

    fn texts(
        &self,
        program: &Program,
        core: &mut Core,
        frame: Option<&symbols::Frame>,
    ) -> Vec<Watched> {
        let mut text = |expression: &String| {
            let value = core.attempt(|core| {
                let place = program.place(expression, frame, core)?;
                Ok(program.value(expression, &place, self.format, frame, core)?)
            });
            match value {
                Ok(value) => Watched::Value(value),
                Err(error) => Watched::Error(error.0),
            }
        };
        self.expressions.iter().map(&mut text).collect()
    }

    /// One number for each variable, with as few requests as possible.
    fn numbers(&mut self, program: &Program, core: &mut Core) -> Vec<Option<f64>> {
        let places = self.places.get_or_insert_with(|| {
            let place = |expression: &String| {
                let place = program.place(expression, None, core).ok()?;
                // Structures have no number.
                (place.is_fixed() && program.size_of(&place) <= 8).then_some(place)
            };
            self.expressions.iter().map(place).collect()
        });
        let wanted = places.iter().flatten().filter_map(|place| {
            let address = place.address()?;
            Some((address, program.size_of(place)))
        });
        let mut blocks = Vec::new();
        for (address, size) in merge(wanted.collect()) {
            let mut data = vec![0; size as usize];
            if core.read_memory(address, &mut data).is_ok() {
                blocks.push((address, data));
            }
        }
        let read = |place: &Place| {
            let address = place.address()?;
            let size = program.size_of(place) as usize;
            let bytes = blocks.iter().find_map(|(start, data)| {
                let first = address.checked_sub(*start)? as usize;
                data.get(first..first + size)
            })?;
            program.number_in(place, bytes)
        };
        let mut numbers: Vec<_> = places.iter().map(|p| p.as_ref().and_then(read)).collect();
        // The others move, for example behind a pointer.
        for ((number, place), expression) in numbers.iter_mut().zip(places).zip(&self.expressions) {
            if place.is_none()
                && let Ok(place) = program.place(expression, None, core)
                && let Ok(value) = program.value(expression, &place, Format::Automatic, None, core)
            {
                *number = value.number;
            }
        }
        numbers
    }
}

/// Joins ranges that are close to each other.
fn merge(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (address, size) in ranges {
        let end = address + size;
        // Reading a register of a peripheral can change it, so its neighbours
        // must stay untouched.
        let gap = if address >= 0x4000_0000 { 0 } else { GAP };
        match merged.last_mut() {
            Some((start, length)) if address <= *start + *length + gap => {
                *length = (*length).max(end - *start);
            }
            _ => merged.push((address, size)),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use crate::stand_in::Shared;

    fn next(watch: &mut Watch, program: &Program, core: &mut Core) -> Samples {
        let start = Instant::now();
        loop {
            if let Some(samples) = watch.tick(program, core, start) {
                return samples;
            }
        }
    }

    /// The first values after that are taken before anybody knows.
    #[test]
    fn no_value_is_shown_that_a_chip_in_stop_made_up() {
        let elf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../symbols/tests/data/sample-O0.elf");
        let program = Program::load(&elf).unwrap().0;
        let shared = Shared::default();
        let mut core = shared.connect("STM32F446RE");
        let place = program.place("total", None, &mut core).unwrap();
        shared.chip().words.insert(place.address().unwrap(), 5);
        let mut watch = Watch::new(vec!["total".into()], HIGHEST_RATE, Format::Automatic);
        let samples = next(&mut watch, &program, &mut core);
        assert!(
            samples
                .points
                .iter()
                .all(|point| point.values == [Some(5.0)])
        );

        (shared.chip().in_stop, shared.chip().made_up) = (true, 7);
        for _ in 0..4 {
            let samples = next(&mut watch, &program, &mut core);
            assert!(samples.points.iter().all(|point| point.values == [None]));
            let is_error = |value: &Watched| matches!(value, Watched::Error(_));
            assert!(samples.values.iter().all(is_error));
        }
    }

    #[test]
    fn catches_up_on_small_delays_only() {
        let due = Instant::now() + Duration::from_secs(1);
        let ms = Duration::from_millis;
        assert_eq!(following(due, ms(1), due + ms(2)), due + ms(1));
        let late = due + ms(500);
        assert_eq!(following(due, ms(1), late), late - LATE);
    }

    #[test]
    fn reads_neighbours_together() {
        assert_eq!(
            merge(vec![(0x2000_0010, 4), (0x2000_0000, 2), (0x2000_1000, 4)]),
            [(0x2000_0000, 0x14), (0x2000_1000, 4)]
        );
        // A gap between registers of a peripheral is never read.
        assert_eq!(
            merge(vec![(0x4000_0000, 4), (0x4000_0008, 4)]),
            [(0x4000_0000, 4), (0x4000_0008, 4)]
        );
    }
}
