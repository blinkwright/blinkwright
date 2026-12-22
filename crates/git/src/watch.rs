//! Notices that another program has changed the repository.

use std::{
    fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::Path,
};

use crate::Repository;

/// Old repositories can have thousands of branches in files of their own.
const MOST_FILES: usize = 2000;

impl Repository {
    /// Another number after a commit, a switch, a fetch or a change of what is
    /// staged. It looks only at the times of a few files and starts nothing,
    /// so it can be asked for often.
    pub fn stamp(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        let own = [
            "HEAD",
            "index",
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
        ];
        for name in own {
            look(&self.git_dir.join(name), &mut hasher);
        }
        for name in ["config", "packed-refs"] {
            look(&self.common_dir.join(name), &mut hasher);
        }
        let mut left = MOST_FILES;
        walk(&self.common_dir.join("refs"), &mut left, &mut hasher);
        hasher.finish()
    }
}

fn look(path: &Path, hasher: &mut DefaultHasher) {
    let data = fs::symlink_metadata(path).ok();
    let seen = data.map(|data| (data.len(), data.modified().ok()));
    seen.hash(hasher);
}

fn walk(folder: &Path, left: &mut usize, hasher: &mut DefaultHasher) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<_> = entries.map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if *left == 0 {
            return;
        }
        *left -= 1;
        path.hash(hasher);
        if path.is_dir() {
            walk(&path, left, hasher);
        } else {
            look(&path, hasher);
        }
    }
}
