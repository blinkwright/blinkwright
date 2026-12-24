//! Systems without a package. The user gets the new version from the website or
//! from the source code.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::{ByHand, Release, Result};

pub fn place() -> std::result::Result<PathBuf, ByHand> {
    Err(ByHand::OwnBuild)
}

pub fn prepare(_: &Release, _: impl FnMut(u64) -> bool) -> Result<()> {
    Err(ByHand::OwnBuild.advice().into())
}

pub fn helper() -> bool {
    false
}

pub fn install_ready(_: Option<&Path>) -> bool {
    false
}

pub fn install_here() -> Result<String> {
    Err(ByHand::OwnBuild.advice().into())
}

pub fn start_helper(_: Option<&Path>) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn opened() {}
