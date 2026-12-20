//! The history of watched numbers, for the plot and the small trends.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Instant,
};

use api::Sample;

/// Lines in the plot. More would need colors that are hard to tell apart.
pub const MOST_PLOTTED: usize = 3;
pub const WINDOWS: [u32; 3] = [6, 20, 60];
/// The plot runs a little behind, so that the newest samples are always there
/// and it moves evenly.
const DELAY: f64 = 0.1;
const MAX_POINTS: usize = 1_000_000;

pub type Trace = VecDeque<(f64, f32)>;

#[derive(Default)]
pub struct Traces {
    traces: HashMap<String, Trace>,
    /// The place in the list chooses the color.
    plotted: [Option<String>; MOST_PLOTTED],
    /// Variables that had their chance to get into the plot by themselves.
    /// From then on, the user decides.
    known: HashSet<String>,
    /// Time of the newest sample.
    newest: f64,
    /// When the engine's clock was zero, as far as known here.
    origin: Option<Instant>,
}

impl Traces {
    pub fn push(&mut self, expressions: &[String], points: &[Sample]) {
        let Some(last) = points.last() else { return };
        self.newest = last.time;
        let origin = Instant::now().checked_sub(std::time::Duration::from_secs_f64(last.time));
        // Messages are late but never early, so the earliest origin is right.
        self.origin = match (self.origin, origin) {
            (Some(known), Some(new)) => Some(known.min(new)),
            (known, new) => known.or(new),
        };
        let oldest = last.time - f64::from(WINDOWS[WINDOWS.len() - 1]);
        let limit = MAX_POINTS / expressions.len().max(1);
        for (index, expression) in expressions.iter().enumerate() {
            let values = points.iter().filter_map(|point| {
                let value = (*point.values.get(index)?)?;
                Some((point.time, value as f32))
            });
            if !self.traces.contains_key(expression) {
                self.traces.insert(expression.clone(), Trace::new());
            }
            let trace = self.traces.get_mut(expression).expect("just inserted");
            trace.extend(values);
            if trace.len() > limit {
                trace.drain(..trace.len() - limit);
            }
            if trace.capacity() > 2 * limit {
                trace.shrink_to(limit);
            }
            while trace.front().is_some_and(|(time, _)| *time < oldest) {
                trace.pop_front();
            }
        }
        for expression in expressions {
            let numbers = self.traces.get(expression).is_some_and(|t| !t.is_empty());
            if numbers && self.known.insert(expression.clone()) {
                self.plot(expression);
            }
        }
    }

    /// A new connection starts its clock again.
    pub fn clear(&mut self) {
        self.traces.clear();
        self.newest = 0.0;
        self.origin = None;
    }

    /// Forgets variables that are not watched any more.
    pub fn keep(&mut self, expressions: &[String]) {
        self.traces.retain(|name, _| expressions.contains(name));
        self.known.retain(|name| expressions.contains(name));
        for slot in &mut self.plotted {
            slot.take_if(|name| !expressions.contains(name));
        }
    }

    pub fn get(&self, expression: &str) -> Option<&Trace> {
        self.traces
            .get(expression)
            .filter(|trace| !trace.is_empty())
    }

    /// Which color the variable has in the plot.
    pub fn slot(&self, expression: &str) -> Option<usize> {
        let mut slots = self.plotted.iter();
        slots.position(|name| name.as_deref() == Some(expression))
    }

    pub fn plotted(&self) -> impl Iterator<Item = (usize, &str)> {
        let slots = self.plotted.iter().enumerate();
        slots.filter_map(|(slot, name)| Some((slot, name.as_deref()?)))
    }

    /// Returns false if the plot is full.
    fn plot(&mut self, expression: &str) -> bool {
        let free = self.plotted.iter_mut().find(|slot| slot.is_none());
        free.map(|slot| *slot = Some(expression.into())).is_some()
    }

    pub fn toggle_plot(&mut self, expression: &str) -> bool {
        if let Some(slot) = self.slot(expression) {
            self.plotted[slot] = None;
            return true;
        }
        self.plot(expression)
    }

    /// The time at the right edge of the plot.
    pub fn now(&self, running: bool) -> f64 {
        let estimate = self.origin.map(|origin| origin.elapsed().as_secs_f64());
        match estimate {
            Some(time) if running => (time - DELAY).min(self.newest),
            _ => self.newest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_timestamps_cannot_overfill_history() {
        let mut traces = Traces::default();
        let expressions: Vec<_> = (0..100).map(|i| i.to_string()).collect();
        let points = vec![sample(0.5, &[Some(1.0)]); MAX_POINTS / 100 + 2];
        traces.push(&expressions, &points);
        assert_eq!(traces.get("0").unwrap().len(), MAX_POINTS / 100);
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn sample(time: f64, values: &[Option<f64>]) -> Sample {
        Sample {
            time,
            values: values.into(),
        }
    }

    #[test]
    fn keeps_the_newest_minute() {
        let mut traces = Traces::default();
        let all = names(&["a", "b"]);
        traces.push(&all, &[sample(0.0, &[Some(1.0), None])]);
        traces.push(&all, &[sample(59.0, &[Some(2.0), None])]);
        assert_eq!(traces.get("a").unwrap().len(), 2);
        traces.push(&all, &[sample(61.0, &[Some(3.0), None])]);
        assert_eq!(traces.get("a").unwrap().len(), 2);
        // Not a number, so there is nothing to draw.
        assert!(traces.get("b").is_none());
        assert_eq!(traces.slot("b"), None);
    }

    #[test]
    fn colors_stay_with_their_variable() {
        let mut traces = Traces::default();
        let all = names(&["a", "b", "c", "d"]);
        let one = [Some(1.0); 4];
        traces.push(&all, &[sample(0.0, &one)]);
        assert_eq!(traces.slot("c"), Some(2));
        assert_eq!(traces.slot("d"), None);
        assert!(!traces.toggle_plot("d"), "the plot is full");
        traces.toggle_plot("a");
        assert_eq!((traces.slot("a"), traces.slot("c")), (None, Some(2)));
        // The next samples do not bring back what the user removed.
        traces.push(&all, &[sample(0.1, &one)]);
        assert_eq!((traces.slot("a"), traces.slot("d")), (None, None));
        assert!(traces.toggle_plot("d"));
        assert_eq!(traces.slot("d"), Some(0));
        traces.keep(&names(&["c"]));
        assert_eq!(traces.plotted().collect::<Vec<_>>(), [(2, "c")]);
    }
}
