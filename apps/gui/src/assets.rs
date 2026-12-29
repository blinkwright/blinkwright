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
/// A line that differs from the last commit.
pub const CHANGE_BAR: &str = "blinkwright/change-bar.svg";
/// Lines are missing here.
pub const CHANGE_REMOVED: &str = "blinkwright/change-removed.svg";
/// The name of the program, for a dark and for a light background.
pub const LOGO_DARK: &str = "blinkwright/logo-dark.svg";
pub const LOGO_LIGHT: &str = "blinkwright/logo-light.svg";
/// The braces of the logo, for small places.
pub const BRACES: &str = "blinkwright/braces.svg";

gpui_kit::assets::icon_assets!(
    FileIcons,
    [
        Upload,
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
        Binary,
        Braces,
        Archive,
        ArchiveRestore,
        ArrowDownToLine,
        ArrowRightLeft,
        ArrowUpFromLine,
        CircleCheck,
        CircleAlert,
        Cloud,
        CloudDownload,
        CloudUpload,
        Columns2,
        Copy,
        Eye,
        EyeOff,
        GitBranch,
        GitBranchPlus,
        GitCommitHorizontal,
        GitCompare,
        GitGraph,
        GitMerge,
        GitMergeConflict,
        GitPullRequestArrow,
        Hourglass,
        Info,
        Pencil,
        Plug,
        RefreshCw,
        Rows2,
        Square,
        SquareCheck,
        SquareFunction,
        Tag,
        Trash,
        Undo2,
        Variable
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
            CHANGE_BAR => Ok(Some(Cow::Borrowed(include_bytes!("change-bar.svg")))),
            CHANGE_REMOVED => Ok(Some(Cow::Borrowed(include_bytes!("change-removed.svg")))),
            LOGO_DARK => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/brand/logo-dark.svg"
            )))),
            LOGO_LIGHT => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/brand/logo-light.svg"
            )))),
            BRACES => Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/brand/braces.svg"
            )))),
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

#[test]
fn the_logo_is_bundled() {
    for logo in [LOGO_DARK, LOGO_LIGHT] {
        let logo = Assets.load(logo).unwrap().unwrap();
        assert!(logo.starts_with(b"<?xml"));
        // GPUI draws it with twice this size, or four times on a sharp screen.
        // The graphics of a Raspberry Pi 4 show nothing above 4096.
        let text = std::str::from_utf8(&logo).unwrap();
        assert!(text.contains(r#"<svg width="822" height="216""#));
    }
}
