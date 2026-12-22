//! Chooses the loader for a flash memory beside the chip, before anything is
//! written.

use std::path::{Path, PathBuf};

use api::LoaderEntry;
use probe::{
    external::{Loader, is_outside},
    image::{self, Part},
};
use project::Project;

use crate::{Error, Result, error};

/// Those of ST for the family of the chip, first the ones for exactly this chip.
/// Without a chip, all.
pub(crate) fn list(project: &Project) -> Vec<LoaderEntry> {
    let chip = &project.target.chip;
    let files = tools::flash_loaders();
    let loaders = files.iter().filter_map(|file| Loader::read(file).ok());
    let mut entries: Vec<_> = loaders
        .filter(|loader| loader.is_ordinary() && loader.fits_family(chip))
        .map(|loader| LoaderEntry {
            for_chip: loader.is_for(chip),
            board: loader.board().unwrap_or_default().into(),
            address: loader.address,
            size: loader.size,
            sector: loader.sector,
            name: loader.name,
        })
        .collect();
    entries.sort_by(|a, b| (!a.for_chip, &a.name).cmp(&(!b.for_chip, &b.name)));
    entries
}

/// The loader that these files need. None if all of them belongs into the chip.
pub(crate) fn needed(
    folder: &Path,
    project: &Project,
    files: &[PathBuf],
) -> Result<Option<Loader>> {
    let chip = &project.target.chip;
    if !chip.to_ascii_uppercase().starts_with("STM32") {
        return Ok(None);
    }
    let mut parts = Vec::new();
    for file in files {
        parts.extend(image::parts(file)?);
    }
    parts.retain(|part| is_outside(part.address));
    let Some(first) = parts.iter().map(|part| part.address).min() else {
        return Ok(None);
    };
    let name = project.target.flash_loader.trim();
    if name.is_empty() {
        let bytes: usize = parts.iter().map(|part| part.data.len()).sum();
        return error(format!(
            "{bytes} bytes of the program belong to {first:#010x}, outside of the chip. Choose \
             the external flash of your board in the project settings"
        ));
    }
    let loader = Loader::read(&find(folder, name)?)?;
    check(&loader, chip, &parts)?;
    Ok(Some(loader))
}

/// ST's loader with this name, or a file seen from the project folder.
fn find(folder: &Path, name: &str) -> Result<PathBuf> {
    if name.to_ascii_lowercase().ends_with(".stldr") {
        return Ok(folder.join(name));
    }
    let mut files = tools::flash_loaders().into_iter();
    files
        .find(|file| file.file_stem().is_some_and(|stem| stem == name))
        .ok_or_else(|| {
            Error(format!(
                "the loader {name} was not found. Install STM32CubeProgrammer, or choose another \
                 external flash in the project settings"
            ))
        })
}

fn check(loader: &Loader, chip: &str, parts: &[Part]) -> Result<()> {
    let name = &loader.name;
    if !loader.is_flash {
        return error(format!(
            "{name} is for RAM, which forgets the program without power. Choose a loader for flash"
        ));
    }
    if !loader.fits_family(chip) {
        return error(format!(
            "{name} is for another family than {chip} and would drive the wrong pins. Choose the \
             external flash of your board in the project settings"
        ));
    }
    if let Some(part) = parts.iter().find(|part| !loader.holds(part)) {
        return error(format!(
            "{} bytes at {:#010x} do not fit into the external flash, which has {} KiB from \
             {:#010x}. Check the linker script",
            part.data.len(),
            part.address,
            loader.size / 1024,
            loader.address
        ));
    }
    Ok(())
}
