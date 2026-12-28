//! Version control in the window.

mod branch_menu;
mod commands;
mod compare;
mod conflict;
mod history;
mod loading;
mod panel;
mod sign_in;
mod state;
#[cfg(test)]
mod window_tests;

use std::path::Path;

pub use branch_menu::{branch_menu, entry};
pub use compare::{Compare, Subject};
pub use conflict::Conflict;
pub use history::History;
pub use panel::GitPanel;
pub use sign_in::Asked;
pub use state::{Action, Failure, Finished, Git, NeedsApproval, Refreshed, Retry, Target};
pub use versions::{ago, now};

use git::Kind;
use gpui_kit::{
    assets::IconName,
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex},
    prelude::FluentBuilder as _,
    *,
};

/// The colour of a changed file. A letter always goes with it, because not
/// everybody sees colours.
pub fn color(kind: Kind, cx: &App) -> Hsla {
    let theme = cx.theme();
    match kind {
        Kind::Added | Kind::New => theme.green,
        Kind::Modified => theme.blue,
        Kind::Renamed => theme.cyan,
        Kind::Deleted => theme.muted_foreground,
        Kind::Conflict => theme.red,
    }
}

/// Such as `M` at the end of a row.
pub fn letter(kind: Kind, cx: &App) -> impl IntoElement + use<> {
    div()
        .w(px(12.))
        .flex_none()
        .text_center()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(kind, cx))
        .child(if kind == Kind::New {
            "N"
        } else {
            kind.letter()
        })
}

pub fn icon(name: IconName) -> Icon {
    Icon::empty().path(name.path())
}

/// Icon, name in the colour of the change, and the folder in grey.
pub fn file_label(path: &Path, kind: Kind, cx: &App) -> Div {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let muted = cx.theme().muted_foreground;
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(
            Icon::new(crate::files::icon(path))
                .xsmall()
                .text_color(muted),
        )
        .child(
            div()
                .flex_none()
                .max_w(relative(0.75))
                .truncate()
                .text_color(color(kind, cx))
                .when(kind == Kind::Deleted, |name| name.line_through())
                .child(crate::palette::file_name(path)),
        )
        .children(parent.map(|parent| {
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(parent.display().to_string())
        }))
}

/// `1 file`, `3 files`.
pub fn count(n: usize, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}
