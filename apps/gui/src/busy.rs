//! What the window shows while something goes on: an hourglass that turns, and a
//! few words. Texts have no dots for it.

use std::{
    collections::HashSet,
    sync::LazyLock,
    time::{Duration, Instant},
};

use gpui_kit::{
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex},
    *,
};

use gpui_kit::assets::IconName as Symbol;

/// One turn over and back, with a rest after each half.
const TURN: f32 = 2.4;
/// The time of a picture while it turns. Each draws the whole window, so an
/// animation with every picture of the screen would keep a core busy.
const PICTURE: f32 = 0.05;
/// The parts of a turn in which it moves.
const MOVES: [std::ops::Range<f32>; 2] = [0.3..0.5, 0.8..1.];

/// All turn together.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// The views that are drawn again soon, because an hourglass is in them.
#[derive(Default)]
struct Turning(HashSet<EntityId>);

impl Global for Turning {}

/// It stands still if the system asks for less motion.
pub(crate) fn hourglass() -> impl IntoElement {
    Hourglass
}

#[derive(IntoElement)]
struct Hourglass;

impl RenderOnce for Hourglass {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let time = match cx.reduce_motion() {
            true => 0.,
            false => (START.elapsed().as_secs_f32() / TURN).fract(),
        };
        if !cx.reduce_motion() {
            draw_again(until_next(time), window.current_view(), cx);
        }
        let turn = Transformation::rotate(percentage(turned(time)));
        let icon = Icon::new(Symbol::Hourglass).xsmall().transform(turn);
        div().flex_none().child(icon)
    }
}

/// Once for each view, also if it has many of them.
pub(crate) fn draw_again(wait: Duration, view: EntityId, cx: &mut App) {
    if !cx.default_global::<Turning>().0.insert(view) {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        cx.update(|cx| {
            cx.default_global::<Turning>().0.remove(&view);
            cx.notify(view);
        });
    })
    .detach();
}

/// The next picture, or the end of the rest.
fn until_next(time: f32) -> Duration {
    let is_moving = MOVES.iter().any(|part| part.contains(&time));
    let next = MOVES
        .iter()
        .map(|part| part.start)
        .find(|start| *start > time);
    let rest = (next.unwrap_or(1. + MOVES[0].start) - time) * TURN;
    Duration::from_secs_f32(if is_moving {
        PICTURE
    } else {
        rest.max(PICTURE)
    })
}

/// The sand has to run before it is turned again.
fn turned(time: f32) -> f32 {
    let half = |time: f32| ease_in_out((time / 0.2).clamp(0., 1.)) / 2.;
    (half(time - MOVES[0].start) + half(time - MOVES[1].start)).clamp(0., 1.)
}

/// In the size and the colour of what is around it.
pub(crate) fn working(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    let has_text = !text.is_empty();
    let line = h_flex().gap(px(6.)).child(hourglass());
    line.children(has_text.then(|| div().min_w_0().truncate().child(text)))
}

/// The same as a small grey hint.
pub(crate) fn busy(text: impl Into<SharedString>, cx: &App) -> Div {
    working(text)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::{turned, until_next};

    #[test]
    fn the_hourglass_rests_after_each_half() {
        for (time, angle) in [(0., 0.), (0.3, 0.), (0.5, 0.5), (0.8, 0.5), (1., 1.)] {
            assert!((turned(time) - angle).abs() < 0.001, "{time}");
        }
    }

    /// A picture for each frame of the screen kept a whole core busy.
    #[test]
    fn it_is_drawn_only_while_it_turns() {
        let (mut time, mut pictures) = (0., 0);
        while time < 1. {
            time += until_next(time).as_secs_f32() / super::TURN;
            pictures += 1;
        }
        assert!((15..=25).contains(&pictures), "{pictures}");
    }

    /// Dots stay in menus, where they tell that a question follows.
    #[test]
    fn what_goes_on_has_an_hourglass_and_no_dots() {
        let verbs = [
            "Analyzing",
            "Asking",
            "Building",
            "Checking",
            "Downloading",
            "Getting",
            "Loading",
            "Looking",
            "Reading",
            "Removing",
            "Searching",
            "Sending",
            "Stopping",
            "Telling",
            "Unpacking",
        ];
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let text = fs::read_to_string(&path).unwrap_or_default();
                let mut lines = text.lines().filter(|line| line.contains('…'));
                let old =
                    lines.find(|line| verbs.iter().any(|verb| line.contains(&format!("\"{verb}"))));
                assert_eq!(old, None, "{}: use `busy`", path.display());
            }
        }
    }
}
