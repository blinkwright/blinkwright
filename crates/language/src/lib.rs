//! Code assistance for C and C++ through `clangd`, the language server of the
//! LLVM project. This crate knows nothing about the user interface.

mod clangd;
mod client;
mod edits;

pub use clangd::{Clangd, compile_commands};
pub use client::{Client, Error, Event};
pub use edits::{edits_by_file, replace, replace_each};
pub use lsp_types;

use std::{path::Path, path::PathBuf, str::FromStr as _};

use lsp_types::{TextDocumentIdentifier, Uri, request::Request};

pub fn path_to_uri(path: &Path) -> Option<Uri> {
    Uri::from_str(url::Url::from_file_path(path).ok()?.as_str()).ok()
}

pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    url::Url::parse(uri.as_str()).ok()?.to_file_path().ok()
}

/// clangd's own request to go from a source file to its header and back.
pub enum SwitchSourceHeader {}

impl Request for SwitchSourceHeader {
    type Params = TextDocumentIdentifier;
    type Result = Option<Uri>;
    const METHOD: &'static str = "textDocument/switchSourceHeader";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_with_spaces_and_accents_survive() {
        let path = std::env::temp_dir().join("my project/più.c");
        let uri = path_to_uri(&path).unwrap();
        assert!(!uri.as_str().contains(' '));
        assert_eq!(uri_to_path(&uri).unwrap(), path);
    }
}
