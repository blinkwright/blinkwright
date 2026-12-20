//! Our own icons, with the component library's icons as a fallback.

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString, assets::Assets as KitAssets};

pub const BREAKPOINT: &str = "blinkwright/breakpoint.svg";

pub const BREAKPOINT_OFF: &str = "blinkwright/breakpoint-off.svg";

/// Stops only sometimes.
pub const BREAKPOINT_RULE: &str = "blinkwright/breakpoint-rule.svg";

/// Prints a message instead of stopping.
pub const BREAKPOINT_MESSAGE: &str = "blinkwright/breakpoint-message.svg";

/// The program is halted at a breakpoint.
pub const BREAKPOINT_HALTED: &str = "blinkwright/breakpoint-halted.svg";

pub const STEP_OVER: &str = "blinkwright/step-over.svg";
pub const STEP_INTO: &str = "blinkwright/step-into.svg";
pub const STEP_OUT: &str = "blinkwright/step-out.svg";
pub const BUILD: &str = "blinkwright/build.svg";

gpui_kit::assets::icon_assets!(
    FileIcons,
    [
        Hammer,
        CircuitBoard,
        FileBox,
        BookOpenText,
        FileDigit,
        Microchip,
        FileCode,
        FileBraces,
        FileCog,
        FileTerminal,
        Binary
    ]
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match path {
            BREAKPOINT => Ok(Some(Cow::Borrowed(include_bytes!("breakpoint.svg")))),
            BREAKPOINT_OFF => Ok(Some(Cow::Borrowed(include_bytes!("breakpoint-off.svg")))),
            BREAKPOINT_RULE => Ok(Some(Cow::Borrowed(include_bytes!("breakpoint-rule.svg")))),
            BREAKPOINT_MESSAGE => Ok(Some(Cow::Borrowed(include_bytes!(
                "breakpoint-message.svg"
            )))),
            BREAKPOINT_HALTED => Ok(Some(Cow::Borrowed(include_bytes!("breakpoint-halted.svg")))),
            STEP_OVER => Ok(Some(Cow::Borrowed(include_bytes!("step-over.svg")))),
            STEP_INTO => Ok(Some(Cow::Borrowed(include_bytes!("step-into.svg")))),
            STEP_OUT => Ok(Some(Cow::Borrowed(include_bytes!("step-out.svg")))),
            BUILD => Ok(Some(Cow::Borrowed(include_bytes!("build.svg")))),
            _ => match FileIcons.load(path)? {
                Some(bytes) => Ok(Some(bytes)),
                None => KitAssets.load(path),
            },
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = KitAssets.list(path)?;
        paths.extend(FileIcons.list(path)?);
        Ok(paths)
    }
}
