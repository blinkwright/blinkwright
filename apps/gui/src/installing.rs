//! The small window while a new version is installed. Without it, nothing would
//! be on the screen, and people would start the old version again.

use std::time::Duration;

use gpui_kit::{
    component::{ActiveTheme as _, TitleBar, v_flex},
    *,
};
use updates::ASKS_FOR_PASSWORD;

use crate::{assets, busy::working, load_theme, preferences};

const LOOK: Duration = Duration::from_millis(200);
/// The new version needs a moment until its window is there.
const OPENING: Duration = Duration::from_secs(1);

/// Stays until the new version comes. Who closes it stops nothing.
pub(crate) fn show(version: String) {
    let application = gpui_kit::application().with_assets(assets::Assets);
    application.run(move |cx| {
        gpui_kit::init(cx);
        let settings = settings::folder().map(|folder| folder.join("settings.toml"));
        preferences::init(settings, cx);
        load_theme(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        open(version, cx);
        cx.activate(true);
        close_after(updates::is_over, cx);
    });
}

fn open(version: String, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(440.), px(170.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("com.blinkwright.app".into()),
        ..TitleBar::window_options()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Installing Blinkwright");
        preferences::apply_theme(window, cx);
        cx.new(|_| Installing { version })
    })
    .detach_and_log_err(cx);
}

fn close_after(is_over: impl Fn() -> bool + 'static, cx: &mut App) {
    cx.spawn(async move |cx| {
        let timer = |time| cx.background_executor().timer(time);
        while !is_over() {
            timer(LOOK).await;
        }
        timer(OPENING).await;
        cx.update(|cx| {
            for window in cx.windows() {
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            }
        });
    })
    .detach();
}

struct Installing {
    version: String,
}

impl Render for Installing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let next = match ASKS_FOR_PASSWORD {
            true => "Linux asks for your password. Then Blinkwright opens again by itself.",
            false => "Blinkwright opens again by itself in a moment.",
        };
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(TitleBar::new())
            .child(
                v_flex()
                    .flex_1()
                    .justify_center()
                    .px_6()
                    .pb_6()
                    .gap_2()
                    .child(
                        working(format!("Installing Blinkwright {}", self.version))
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        div()
                            .debug_selector(|| "installing-next".into())
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(next),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::{LOOK, OPENING, close_after, open};

    #[gpui_kit::test]
    fn stays_until_the_new_version_comes(cx: &mut TestAppContext) {
        let is_over = Rc::new(Cell::new(false));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::preferences::init(None, cx);
            crate::load_theme(cx);
            open("9.0.0".into(), cx);
            let over = is_over.clone();
            close_after(move || over.get(), cx);
        });
        cx.run_until_parked();
        let window = cx.windows()[0];
        let mut window = VisualTestContext::from_window(window, cx);
        assert!(window.debug_bounds("installing-next").is_some());
        let pass = |time| {
            window.executor().advance_clock(time);
            window.run_until_parked();
            window.windows().len()
        };
        assert_eq!(pass(LOOK * 50), 1, "the installation goes on");
        is_over.set(true);
        pass(LOOK);
        assert_eq!(pass(OPENING), 0);
    }
}
