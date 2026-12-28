//! What a page of code shows until its lines are there.

use std::time::{Duration, Instant};

use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};

/// Most files are there sooner, and a page that only flashes disturbs.
const PATIENCE: Duration = Duration::from_millis(150);

/// Where the bars begin, and how long they are, in parts of a column.
const LINES: [(f32, f32); 18] = [
    (0., 0.34),
    (0., 0.27),
    (0., 0.),
    (0., 0.46),
    (0.05, 0.38),
    (0.05, 0.52),
    (0.1, 0.3),
    (0.1, 0.41),
    (0.05, 0.04),
    (0.05, 0.25),
    (0., 0.03),
    (0., 0.),
    (0., 0.4),
    (0.05, 0.47),
    (0.05, 0.33),
    (0.1, 0.44),
    (0.05, 0.04),
    (0., 0.03),
];

/// Whether it takes so long that the page has to say so. If not yet, the view
/// is drawn again when it does.
pub(super) fn is_long(since: Instant, view: EntityId, cx: &mut App) -> bool {
    let now = cx.background_executor().now();
    let waited = now.saturating_duration_since(since);
    if waited < PATIENCE {
        crate::busy::draw_again(PATIENCE - waited, view, cx);
    }
    waited >= PATIENCE
}

/// Bars in the place of code. They stand still, because the hourglass beside
/// them turns already.
pub(super) fn bars(columns: usize, cx: &App) -> impl IntoElement + use<> {
    let (color, size) = (
        cx.theme().border,
        crate::preferences::get(cx).editor.font_size as f32,
    );
    let line = move |(start, length): (f32, f32)| {
        h_flex()
            .h(px(size * 1.5))
            .child(div().flex_none().w(relative(start)))
            .child(
                div()
                    .h(px(size * 0.6))
                    .w(relative(length))
                    .rounded(px(3.))
                    .bg(color),
            )
    };
    let column = move |index| {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt_1()
            .pl(px(56.))
            .pr_3()
            .when(index > 0, |column| column.border_l_1().border_color(color))
            .children(LINES.map(line))
    };
    h_flex()
        .debug_selector(|| "code-comes".into())
        .flex_1()
        .min_h_0()
        .items_start()
        .overflow_hidden()
        .children((0..columns).map(column))
}
