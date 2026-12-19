//! The debugger as the user sees it. The engine does the work.

mod bottom;
mod inspector;
mod memory;
mod peripherals;
mod plot;
pub mod rules;
mod session;
mod text;
mod traces;
mod tree;

pub use bottom::{BottomPanel, Tab, output_view};
pub use inspector::{Inspector, ShowLine};
pub use session::{Session, SessionEvent};

use gpui_kit::{component::ActiveTheme as _, *};

pub(crate) fn mono(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}
