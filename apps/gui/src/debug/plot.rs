//! Line plot drawn directly on the GPU canvas.

use std::ops::Range;

use gpui_kit::*;

use super::traces::Trace;

/// A longer pause between two samples is drawn as a gap, for example while the
/// program stood still.
const GAP: f64 = 0.5;

/// One line, reduced to a minimum and maximum per pixel column. Short peaks
/// therefore stay visible at any zoom level.
pub struct Series {
    columns: Vec<Option<(f32, f32)>>,
    /// Empty columns in a row that are still connected.
    bridge: usize,
    color: Hsla,
}

impl Series {
    pub fn new(
        trace: &Trace,
        time: Range<f64>,
        values: Range<f32>,
        columns: usize,
        color: Hsla,
    ) -> Self {
        let seconds = time.end - time.start;
        Self {
            columns: reduce(trace, &time, &values, columns),
            bridge: (GAP / seconds * columns as f64).ceil() as usize,
            color,
        }
    }
}

/// The part of a trace that is visible.
fn visible<'a>(trace: &'a Trace, time: &Range<f64>) -> impl Iterator<Item = &'a (f64, f32)> {
    let first = trace.partition_point(|(at, _)| *at < time.start);
    let last = trace.partition_point(|(at, _)| *at <= time.end);
    trace.range(first..last.max(first))
}

fn reduce(
    trace: &Trace,
    time: &Range<f64>,
    values: &Range<f32>,
    count: usize,
) -> Vec<Option<(f32, f32)>> {
    let mut columns = vec![None; count];
    let per_second = count as f64 / (time.end - time.start);
    let height = (values.end - values.start).max(f32::EPSILON);
    for (at, value) in visible(trace, time) {
        let column = (((at - time.start) * per_second) as usize).min(count.saturating_sub(1));
        let value = (value - values.start) / height;
        if let Some(column) = columns.get_mut(column) {
            let (low, high) = column.unwrap_or((value, value));
            *column = Some((value.min(low), value.max(high)));
        }
    }
    columns
}

/// Round limits that contain all visible values, and zero if it is near.
pub fn limits(trace: &Trace, time: &Range<f64>) -> Range<f32> {
    let values = visible(trace, time).map(|(_, value)| *value);
    let (low, high) = values
        .filter(|value| value.is_finite())
        .fold((f32::MAX, f32::MIN), |(low, high), value| {
            (low.min(value), high.max(value))
        });
    if low > high {
        return 0.0..1.0;
    }
    // Small changes around a large value need a scale without the zero.
    let far = high - low < high.abs().max(low.abs()) * 0.1 && high != low;
    let (low, high) = if far {
        (low, high)
    } else {
        (low.min(0.0), high.max(0.0))
    };
    if low == high {
        return 0.0..1.0;
    }
    let step = round_up((high - low) / 4.0);
    (low / step).floor() * step..(high / step).ceil() * step
}

/// The next number of the form 1, 2, 2.5 or 5 times a power of ten.
fn round_up(value: f32) -> f32 {
    let power = 10f32.powf(value.log10().floor());
    let steps = [1.0, 2.0, 2.5, 5.0, 10.0].map(|step| step * power);
    *steps
        .iter()
        .find(|step| **step >= value * 0.999)
        .unwrap_or(&steps[4])
}

/// `grid` is its color and the number of parts from left to right.
pub fn plot(series: Vec<Series>, grid: Option<(Hsla, u32)>, stroke: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if let Some((color, parts)) = grid {
                paint_grid(bounds, color, parts, window);
            }
            for line in &series {
                paint_series(bounds, line, stroke, window);
            }
        },
    )
    .size_full()
}

fn paint_grid(bounds: Bounds<Pixels>, color: Hsla, parts: u32, window: &mut Window) {
    for i in 0..=4 {
        let y = bounds.top() + (bounds.size.height - px(1.)) * (i as f32 / 4.0);
        let line = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.)));
        window.paint_quad(fill(line, color));
    }
    for i in 1..parts {
        let x = bounds.left() + bounds.size.width * (i as f32 / parts as f32);
        let line = Bounds::new(point(x, bounds.top()), size(px(1.), bounds.size.height));
        window.paint_quad(fill(line, color));
    }
}

fn paint_series(bounds: Bounds<Pixels>, series: &Series, stroke: f32, window: &mut Window) {
    if series.columns.len() < 2 {
        return;
    }
    let step = bounds.size.width.as_f32() / (series.columns.len() - 1) as f32;
    let y = |value: f32| bounds.bottom() - bounds.size.height * value.clamp(0.0, 1.0);
    let mut path = PathBuilder::stroke(px(stroke));
    // The last point and its column.
    let mut last: Option<(f32, usize)> = None;
    let mut drawn = false;
    for (i, column) in series.columns.iter().enumerate() {
        let Some((low, high)) = *column else {
            continue;
        };
        let x = bounds.left() + px(i as f32 * step);
        let previous = last.filter(|(_, at)| i - at <= series.bridge.max(1));
        // Enter each column at the end nearest to the line, so that steep
        // falling edges stay smooth.
        let (near, far) = match previous {
            Some((value, _)) if (value - low).abs() > (value - high).abs() => (high, low),
            _ => (low, high),
        };
        if previous.is_some() {
            path.line_to(point(x, y(near)));
            drawn = true;
        } else {
            path.move_to(point(x, y(near)));
        }
        if far != near {
            path.line_to(point(x, y(far)));
            drawn = true;
        }
        last = Some((far, i));
    }
    if drawn && let Ok(path) = path.build() {
        window.paint_path(path, series.color);
    }
}

#[cfg(test)]
mod tests {
    use super::{Trace, limits, reduce};

    #[test]
    fn keeps_short_peaks() {
        let mut trace: Trace = (0..1000).map(|i| (f64::from(i) / 1000.0, 1.0)).collect();
        trace[501].1 = 9.0;
        let columns = reduce(&trace, &(0.0..1.0), &(0.0..10.0), 50);
        assert_eq!(columns.len(), 50);
        assert_eq!(columns[25], Some((0.1, 0.9)));
        assert_eq!(columns[24], Some((0.1, 0.1)));
    }

    #[test]
    fn shows_only_the_chosen_time() {
        let trace = Trace::from([(1.0, 5.0), (2.0, 6.0), (3.0, 7.0)]);
        let columns = reduce(&trace, &(1.5..2.5), &(0.0..10.0), 10);
        assert_eq!(columns.iter().flatten().count(), 1);
        assert_eq!(columns[5], Some((0.6, 0.6)));
        assert!(
            reduce(&Trace::new(), &(0.0..1.0), &(0.0..1.0), 4)
                .iter()
                .all(Option::is_none)
        );
    }

    #[test]
    fn limits_are_round() {
        let of = |values: &[f32]| {
            let trace = values.iter().map(|value| (0.5, *value)).collect();
            limits(&trace, &(0.0..1.0))
        };
        assert_eq!(of(&[0.0, 2980.0]), 0.0..3000.0);
        assert_eq!(of(&[0.2, 0.71]), 0.0..0.8);
        assert_eq!(of(&[-3.0, 5.0]), -4.0..6.0);
        assert_eq!(of(&[2999.0, 3001.0]), 2999.0..3001.0);
        assert_eq!(of(&[0.0]), 0.0..1.0);
        assert_eq!(of(&[]), 0.0..1.0);
        assert_eq!(of(&[7.0]), 0.0..8.0);
    }
}
