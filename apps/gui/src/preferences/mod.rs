//! The user's settings inside the running program, and the dialogs for them.

mod assistants_view;
pub(crate) mod controls;
mod dialog;
mod drivers_view;
mod guide;
mod project_form;
mod sdks;
mod tools_view;
mod versions;

use std::{fs, path::PathBuf};

use crate::question::error_note;

use gpui_kit::{
    component::{Theme, ThemeMode, WindowExt as _},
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

impl Preferences {
    /// The settings in the file, or those here if it is missing or damaged.
    fn latest(&self) -> Settings {
        let path = self.path.as_deref().filter(|path| path.is_file());
        let read = path.and_then(|path| Settings::load(path).ok());
        read.unwrap_or_else(|| self.settings.clone())
    }
}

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

/// The projects that were opened lately. Tests do not see those of the user.
fn projects(cx: &App) -> Vec<PathBuf> {
    let has_settings = cx.global::<Preferences>().path.is_some();
    has_settings
        .then(client::lately::folders)
        .unwrap_or_default()
}

pub fn change(window: &mut Window, cx: &mut App, change: impl FnOnce(&mut Settings)) {
    let before = get(cx).clone();
    let problem = store(cx, change);
    if *get(cx) == before {
        return;
    }
    if let Some(message) = problem {
        window.push_notification(error_note(message), cx);
    }
    apply_theme(window, cx);
}

/// Changes and saves the settings, and tells all who follow them, also if they
/// stay as they are. Returns why they were not saved.
fn store(cx: &mut App, change: impl FnOnce(&mut Settings)) -> Option<String> {
    let preferences = cx.global_mut::<Preferences>();
    // Another Blinkwright, or an editor, can have changed the file since then.
    preferences.settings = preferences.latest();
    let before = preferences.settings.clone();
    change(&mut preferences.settings);
    let path = preferences.path.as_ref();
    let path = path.filter(|_| preferences.settings != before)?;
    let error = preferences.settings.save(path).err()?;
    let why = storage::explain(&error);
    Some(format!("Cannot save the settings. {why}"))
}

/// Takes over what another Blinkwright, or an editor, has written to the file.
pub fn read_again(window: &mut Window, cx: &mut App) {
    let preferences = cx.global::<Preferences>();
    let latest = preferences.latest();
    if latest != preferences.settings {
        cx.global_mut::<Preferences>().settings = latest;
        apply_theme(window, cx);
    }
}

pub fn apply_theme(window: &mut Window, cx: &mut App) {
    match get(cx).theme {
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
    }
    // All windows have the same colours.
    cx.refresh_windows();
}
