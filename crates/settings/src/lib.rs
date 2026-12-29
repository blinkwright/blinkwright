//! User settings, stored as a small TOML file.
//!
//! Only choices that users really make belong here. Everything else has one
//! good default and no switch.

pub mod command_line;
pub mod hooks;
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const FONT_SIZES: std::ops::RangeInclusive<u32> = 9..=28;
pub const TAB_WIDTHS: [u32; 3] = [2, 4, 8];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub theme: Theme,
    pub updates: Updates,
    pub editor: Editor,
    pub assistance: Assistance,
    pub assistant: Assistant,
    pub tools: Tools,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    System,
    #[default]
    Dark,
    Light,
}

/// What happens when there is a newer version of Blinkwright.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Updates {
    /// Tell the user, who decides.
    #[default]
    Ask,
    /// Download it, and install it at the next start.
    Automatic,
    /// Look only if the user asks for it.
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Editor {
    pub font_size: u32,
    pub tab_width: u32,
    pub wrap_lines: bool,
    pub close_brackets: bool,
    pub save_automatically: bool,
    pub format_on_save: bool,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            font_size: 13,
            tab_width: 4,
            wrap_lines: false,
            close_brackets: true,
            save_automatically: false,
            format_on_save: false,
        }
    }
}

/// Help while writing code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Assistance {
    /// Off: suggestions appear only on request.
    pub suggest_while_typing: bool,
    pub show_documentation: bool,
    pub underline_problems: bool,
}

impl Default for Assistance {
    fn default() -> Self {
        Self {
            suggest_while_typing: true,
            show_documentation: true,
            underline_problems: true,
        }
    }
}

/// The AI assistant that the user connects, as chosen the last time. In the
/// order of the alphabet, so that none is preferred.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Assistant {
    #[default]
    ClaudeCode,
    Codex,
    Cursor,
    VsCode,
    Other,
}

/// Programs found automatically unless a path is given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Tools {
    pub clangd: Option<PathBuf>,
    /// `arm-none-eabi-gcc`.
    pub compiler: Option<PathBuf>,
    pub cmake: Option<PathBuf>,
    pub ninja: Option<PathBuf>,
    /// `picotool`.
    pub pico_tools: Option<PathBuf>,
    /// The folder of the SDK, as in `PICO_SDK_PATH`.
    pub pico_sdk: Option<PathBuf>,
    /// The folder of ESP-IDF, as in `IDF_PATH`.
    pub esp_idf: Option<PathBuf>,
}

impl Settings {
    /// Reads the settings. A missing file gives the defaults.
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut settings: Self = toml::from_str(&text)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        settings.correct();
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write(path, self)
    }

    /// Brings values edited by hand back into range.
    fn correct(&mut self) {
        let editor = &mut self.editor;
        editor.font_size = editor
            .font_size
            .clamp(*FONT_SIZES.start(), *FONT_SIZES.end());
        if !TAB_WIDTHS.contains(&editor.tab_width) {
            editor.tab_width = Editor::default().tab_width;
        }
    }
}

/// What the program remembers by itself. Losing it does no harm.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct History {
    /// Most recent first.
    pub folders: Vec<PathBuf>,
    /// Projects whose user does not want the guide.
    pub without_guide: Vec<PathBuf>,
    /// Sections of the debug panel that show only their title.
    pub folded_sections: Vec<String>,
    /// Dialogs show paths, versions and technical names.
    pub show_details: bool,
    /// Where the last new project was created.
    pub projects_folder: Option<PathBuf>,
    /// The program for files of other tools, by their ending.
    pub applications: BTreeMap<String, PathBuf>,
    /// Projects of the other windows, when an update has closed them all.
    pub open_again: Vec<PathBuf>,
}

impl History {
    const LENGTH: usize = 10;

    pub fn load(path: &Path) -> Self {
        read(path).unwrap_or_default()
    }

    pub fn add_folder(&mut self, folder: PathBuf) {
        self.folders.retain(|known| *known != folder);
        self.folders.insert(0, folder);
        self.folders.truncate(Self::LENGTH);
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write(path, self)
    }
}

/// Reads something that does no harm if it is lost.
pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// One text of a section in a project file, for those who need nothing else of it.
pub fn text_in(file: &str, section: &str, name: &str) -> Option<String> {
    let file: toml::Table = file.parse().ok()?;
    let value = file.get(section)?.get(name)?;
    value.as_str().map(str::to_owned)
}

pub fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let text = toml::to_string_pretty(value).map_err(io::Error::other)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    storage::replace(path, &text)
}

/// The folder for settings, following the habits of each system.
/// `BLINKWRIGHT_CONFIG` replaces it.
pub fn folder() -> Option<PathBuf> {
    if let Some(folder) = env::var_os("BLINKWRIGHT_CONFIG") {
        return Some(folder.into());
    }
    let variable = |name| {
        env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(target_os = "macos") {
        variable("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        variable("APPDATA")?
    } else {
        variable("XDG_CONFIG_HOME").or_else(|| Some(variable("HOME")?.join(".config")))?
    };
    Some(base.join("Blinkwright"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        env::temp_dir()
            .join(format!("blinkwright-{name}-{}", std::process::id()))
            .join("settings.toml")
    }

    #[test]
    fn settings_survive_saving() {
        let path = file("save");
        let mut settings = Settings::load(&path).unwrap();
        assert_eq!(settings, Settings::default());
        settings.editor.font_size = 16;
        settings.theme = Theme::System;
        settings.assistance.suggest_while_typing = false;
        settings.tools.clangd = Some("/opt/clangd".into());
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_partial_file_keeps_the_other_defaults() {
        let path = file("partial");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[editor]\nfont-size = 900\ntab-width = 3\n").unwrap();
        let settings = Settings::load(&path).unwrap();
        assert_eq!(settings.editor.font_size, *FONT_SIZES.end());
        assert_eq!(settings.editor.tab_width, 4);
        assert!(settings.assistance.suggest_while_typing);
        fs::write(&path, "editor = 3").unwrap();
        assert!(Settings::load(&path).is_err());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn history_has_no_duplicates() {
        let mut history = History::default();
        for i in 0..20 {
            history.add_folder(format!("/{}", i % 10).into());
        }
        assert_eq!(history.folders.len(), History::LENGTH);
        assert_eq!(history.folders[0], PathBuf::from("/9"));
    }
}
