//! The programs of a Zephyr build, and the key that signs their updates.

use std::{fs, path::Path, process::Stdio};

use api::{ImageRole, ImageSignature, ProgramImage};
use project::{
    Project,
    zephyr::images::{self, Image, Role, Signature},
};

use crate::{Error, Result, error};

const TOOL: &str = "bootloader/mcuboot/scripts/imgtool.py";

pub fn list(folder: &Path, project: &Project) -> Vec<ProgramImage> {
    let all = images::images(folder, project);
    all.into_iter().map(|image| entry(folder, image)).collect()
}

fn entry(folder: &Path, image: Image) -> ProgramImage {
    let shown = |path: &Path| {
        let path = path.strip_prefix(folder).unwrap_or(path);
        path.to_string_lossy().replace('\\', "/")
    };
    let update_size = || Some(image.update.as_ref()?.metadata().ok()?.len());
    let flash_size = || {
        let file = image.file.clone()?;
        Some(project::export::Image::read(&[file]).ok()?.len())
    };
    ProgramImage {
        role: match image.role {
            Role::Program => ImageRole::Program,
            Role::Bootloader => ImageRole::Bootloader,
            Role::Other => ImageRole::Other,
        },
        size: update_size().or_else(flash_size),
        file: image.file.as_deref().map(shown),
        update: image.update.as_deref().map(shown),
        signature: image.signature.map(|signature| match signature {
            Signature::PublicKey(key) => ImageSignature::PublicKey(shown(&key)),
            Signature::OwnKey(key) => ImageSignature::OwnKey(shown(&key)),
            Signature::Nothing => ImageSignature::Nothing,
        }),
        name: image.name,
        board: image.board,
        core: image.core,
        version: image.version,
        needs_own_port: image.needs_own_port,
    }
}

/// Makes the key with the tool of MCUboot, which also reads it later.
pub fn create_key(folder: &Path, project: &Project) -> Result<String> {
    let kind = images::key_kind(folder, project).map_err(Error)?;
    let key = images::check_new_key(folder, project).map_err(Error)?;
    let workspace = tools::zephyr_workspace(folder);
    let tool = workspace.map(|workspace| workspace.join(TOOL));
    let Some(tool) = tool.filter(|tool| tool.is_file()) else {
        return error(
            "MCUboot is not installed in this version of Zephyr. Install it in Project settings, \
             then try again",
        );
    };
    let environment = tools::zephyr(folder, None)?;
    images::hide_key(folder)?;
    let mut command = tools::background(if cfg!(windows) { "python" } else { "python3" });
    environment.apply(&mut command, tools::search_path_for_builds(None));
    let output = command
        .arg(&tool)
        .args(["keygen", "-t", kind, "-k"])
        .arg(&key)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() || !key.is_file() {
        let text = String::from_utf8_lossy(&output.stderr);
        let last = text.lines().rev().find(|line| !line.trim().is_empty());
        let why = last.unwrap_or("it gave no reason").trim();
        return error(format!("MCUboot could not make the key: {why}"));
    }
    only_for_user(&key)?;
    images::use_key(folder, project)?;
    Ok(images::KEY.into())
}

#[cfg(unix)]
fn only_for_user(key: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(key, fs::Permissions::from_mode(0o600))
}

/// The folder of the user is closed for others on Windows.
#[cfg(not(unix))]
fn only_for_user(key: &Path) -> std::io::Result<()> {
    fs::metadata(key).map(|_| ())
}
