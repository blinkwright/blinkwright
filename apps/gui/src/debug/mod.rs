//! The debugger as the user sees it. The engine does the work.

mod accesses;
mod assembly;
mod bottom;
mod heap;
mod inspector;
mod memory;
mod memory_tools;
mod memory_variables;
mod peripherals;
mod plot;
pub mod rules;
mod serial;
mod session;
mod text;
mod threads;
mod timeline;
mod timing;
mod traces;
mod tree;
mod variables;

#[cfg(feature = "measure")]
pub use bottom::tab;
pub use bottom::{BottomPanel, Tab, output_view};
pub use inspector::{Folded, Inspector, ShowLine};
pub use serial::SerialView;
#[cfg(test)]
pub use serial::change_port;
pub use session::{Session, SessionEvent, ask, sentence};
pub use text::{Text, text_view};

use gpui_kit::{component::ActiveTheme as _, *};

/// Bytes in a short form.
pub(super) fn size_text(bytes: u32) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KB", f64::from(bytes) / 1024.0)
    }
}

/// A hint in place of content that is not there.
fn text_note(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .px_4()
        .font_family(cx.theme().font_family.clone())
        .text_size(px(12.5))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

/// The same while the chip is asked.
fn busy_note(cx: &App) -> AnyElement {
    let line = crate::busy::busy("Reading", cx).px_4();
    line.text_size(px(12.5)).into_any_element()
}

pub(crate) fn mono(cx: &App) -> SharedString {
    cx.theme().mono_font_family.clone()
}
