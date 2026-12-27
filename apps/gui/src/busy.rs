//! What the window shows while something goes on: an hourglass that turns, and a
//! few words. Texts have no dots for it.

use std::time::Duration;

use gpui_kit::{
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex},
    *,
};

use gpui_kit::assets::IconName as Symbol;

/// One turn over and back, with a rest after each half.
const TURN: Duration = Duration::from_millis(2400);

/// It stands still if the system asks for less motion.
pub(crate) fn hourglass() -> impl IntoElement {
    let turn = Animation::new(TURN).repeat().with_easing(turned);
    div()
        .flex_none()
        .child(Icon::new(Symbol::Hourglass).xsmall().with_animation(
            "hourglass",
            turn,
            |icon, part| icon.transform(Transformation::rotate(percentage(part))),
        ))
}

/// The sand has to run before it is turned again.
fn turned(time: f32) -> f32 {
    let half = |time: f32| ease_in_out((time / 0.2).clamp(0., 1.)) / 2.;
    (half(time - 0.3) + half(time - 0.8)).clamp(0., 1.)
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

    use super::turned;

    #[test]
    fn the_hourglass_rests_after_each_half() {
        for (time, angle) in [(0., 0.), (0.3, 0.), (0.5, 0.5), (0.8, 0.5), (1., 1.)] {
            assert!((turned(time) - angle).abs() < 0.001, "{time}");
        }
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
