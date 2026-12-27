//! The user's settings inside the running program, and the dialogs for them.

pub(crate) mod controls;
mod dialog;
mod drivers_view;
mod guide;
mod project_form;
mod sdks;
mod tools_view;
mod versions;

use std::{fs, path::PathBuf};

use gpui_kit::{
    component::{Theme, ThemeMode, WindowExt as _, notification::Notification},
    *,
};
use settings::{Settings, Theme as ThemeChoice};

pub use dialog::{Page, open};
pub use drivers_view::{ChangeDrivers, DriversView};
pub use guide::{Callbacks as GuideCallbacks, open as open_guide};
pub use project_form::probe_name;
#[cfg(feature = "measure")]
pub use tools_view::installing;
pub(crate) use tools_view::{StarterTools, Subject, starter_tools};

pub struct Preferences {
    settings: Settings,
    path: Option<PathBuf>,
    /// Shown once, when a window exists.
    pub problem: Option<SharedString>,
}

impl Global for Preferences {}

/// Reads the settings file. Tests pass `None` and touch no file.
pub fn init(path: Option<PathBuf>, cx: &mut App) {
    let mut problem = None;
    let settings = match path.as_deref().map(Settings::load) {
        Some(Ok(settings)) => settings,
        Some(Err(error)) => {
            // Keep the user's text, since the next change writes a new file.
            let path = path.as_deref().expect("a file was read");
            let kept = path.with_extension("broken.toml");
            fs::rename(path, &kept).ok();
            problem = Some(
                format!(
                    "The settings file could not be read, so the defaults are in use. \
                     The old file is now {}. {}",
                    kept.display(),
                    storage::explain(&error)
                )
                .into(),
            );
            Settings::default()
        }
        None => Settings::default(),
    };
    cx.set_global(Preferences {
        settings,
        path,
        problem,
    });
}

#[cfg(test)]
pub fn use_clangd(path: &std::path::Path, cx: &mut App) {
    let preferences = cx.global_mut::<Preferences>();
    preferences.settings.tools.clangd = Some(path.into());
}

pub fn get(cx: &App) -> &Settings {
    &cx.global::<Preferences>().settings
}

pub fn change(window: &mut Window, cx: &mut App, change: impl FnOnce(&mut Settings)) {
    let before = get(cx).clone();
    let problem = store(cx, change);
    if *get(cx) == before {
        return;
    }
    if let Some(message) = problem {
        window.push_notification(Notification::error(message), cx);
    }
    apply_theme(window, cx);
}

/// Changes and saves the settings, and tells all who follow them, also if they
/// stay as they are. Returns why they were not saved.
fn store(cx: &mut App, change: impl FnOnce(&mut Settings)) -> Option<String> {
    let preferences = cx.global_mut::<Preferences>();
    let before = preferences.settings.clone();
    change(&mut preferences.settings);
    let path = preferences.path.as_ref();
    let path = path.filter(|_| preferences.settings != before)?;
    let error = preferences.settings.save(path).err()?;
    let why = storage::explain(&error);
    Some(format!("Cannot save the settings. {why}"))
}

pub fn apply_theme(window: &mut Window, cx: &mut App) {
    match get(cx).theme {
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
    }
}
