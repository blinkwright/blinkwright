//! Changed lines between two texts, computed here so that no program of the
//! repository is needed.

use std::{
    ops::Range,
    time::{Duration, Instant},
};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// After this time the result is larger than needed, but still right.
const LIMIT: Duration = Duration::from_millis(500);

/// Lines that differ, counted from 0. One side can be empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

fn split(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

pub fn changes(old: &str, new: &str) -> Vec<Hunk> {
    if old == new {
        return Vec::new();
    }
    let (old, new) = (split(old), split(new));
    let end = Some(Instant::now() + LIMIT);
    let mut hunks: Vec<Hunk> = Vec::new();
    for op in capture_diff_slices_deadline(Algorithm::Patience, &old, &new, end) {
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        let (old, new) = (op.old_range(), op.new_range());
        match hunks.last_mut() {
            Some(last) if last.old.end == old.start && last.new.end == new.start => {
                last.old.end = old.end;
                last.new.end = new.end;
            }
            _ => hunks.push(Hunk { old, new }),
        }
    }
    hunks
}

/// `old` with only this change made.
pub fn apply(old: &str, new: &str, hunk: &Hunk) -> String {
    let (old, new) = (split(old), split(new));
    let mut result = old[..hunk.old.start].concat();
    let middle = new[hunk.new.clone()].concat();
    // A last line without its end must not grow together with the next one.
    if !result.is_empty() && !result.ends_with('\n') && !middle.is_empty() {
        result.push('\n');
    }
    result.push_str(&middle);
    let rest = old[hunk.old.end..].concat();
    if !rest.is_empty() && !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    result + &rest
}

/// `new` without this change.
pub fn undo(old: &str, new: &str, hunk: &Hunk) -> String {
    let back = Hunk {
        old: hunk.new.clone(),
        new: hunk.old.clone(),
    };
    apply(new, old, &back)
}

/// Both texts complete, in the format of a patch. `None` stands for a file
/// that does not exist.
pub fn patch(name: &str, old: Option<&str>, new: Option<&str>) -> String {
    let hunks = changes(old.unwrap_or_default(), new.unwrap_or_default());
    patch_with(name, old, new, &hunks)
}

/// The same with the changes that are already known, because to find them can
/// take longer than everything else.
pub fn patch_with(name: &str, old: Option<&str>, new: Option<&str>, hunks: &[Hunk]) -> String {
    let name: String = name
        .chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .collect();
    let header = |prefix: &str, side: Option<&str>| match side {
        Some(_) => format!("{prefix}/{name}"),
        None => "/dev/null".into(),
    };
    let mut patch = format!("--- {}\n+++ {}\n", header("a", old), header("b", new));
    let (old, new) = (old.unwrap_or_default(), new.unwrap_or_default());
    let (old, new) = (split(old), split(new));
    // An empty side counts from 0.
    let start = |lines: &[&str]| usize::from(!lines.is_empty());
    patch.push_str(&format!(
        "@@ -{},{} +{},{} @@\n",
        start(&old),
        old.len(),
        start(&new),
        new.len()
    ));
    let mut add = |sign: char, line: &str| {
        patch.push(sign);
        patch.push_str(line);
        if !line.ends_with('\n') {
            patch.push_str("\n\\ No newline at end of file\n");
        }
    };
    let mut at = 0;
    for hunk in hunks {
        old[at..hunk.old.start]
            .iter()
            .for_each(|line| add(' ', line));
        old[hunk.old.clone()].iter().for_each(|line| add('-', line));
        new[hunk.new.clone()].iter().for_each(|line| add('+', line));
        at = hunk.old.end;
    }
    old[at..].iter().for_each(|line| add(' ', line));
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "one\ntwo\nthree\nfour\nfive\n";
    const NEW: &str = "zero\none\ntwo\n3\nfour\n";

    #[test]
    fn finds_added_changed_and_removed_lines() {
        let hunk = |old, new| Hunk { old, new };
        assert_eq!(
            changes(OLD, NEW),
            [hunk(0..0, 0..1), hunk(2..3, 3..4), hunk(4..5, 5..5)]
        );
        assert_eq!(changes(OLD, OLD), []);
        // Other line endings are a change, unless Git converts them.
        assert_eq!(changes("a\r\n", "a\n"), [hunk(0..1, 0..1)]);
    }

    #[test]
    fn every_change_can_be_taken_or_undone_alone() {
        let hunks = changes(OLD, NEW);
        assert_eq!(apply(OLD, NEW, &hunks[1]), "one\ntwo\n3\nfour\nfive\n");
        assert_eq!(undo(OLD, NEW, &hunks[1]), "zero\none\ntwo\nthree\nfour\n");
        for (old, new) in [
            (OLD, NEW),
            ("a", "a\nb"),
            ("", "x\n"),
            ("a\nb", "b"),
            ("a\n", "a"),
            ("x", ""),
        ] {
            // From the end, so that the earlier places stay right.
            let taken = changes(old, new)
                .iter()
                .rev()
                .fold(old.to_owned(), |text, h| apply(&text, new, h));
            assert_eq!(taken, new, "{old:?} to {new:?}");
            let back = changes(old, new)
                .iter()
                .rev()
                .fold(new.to_owned(), |text, h| undo(old, &text, h));
            assert_eq!(back, old, "{new:?} back to {old:?}");
        }
    }

    #[test]
    fn patches_name_missing_files_and_missing_line_ends() {
        let text = patch("a b.c", None, Some("x"));
        assert_eq!(
            text,
            "--- /dev/null\n+++ b/a b.c\n@@ -0,0 +1,1 @@\n+x\n\\ No newline at end of file\n"
        );
    }

    #[test]
    fn large_files_do_not_take_long() {
        let old: String = (0..60_000).map(|i| format!("{}\n", i * 7 % 1000)).collect();
        let new: String = (0..60_000)
            .map(|i| format!("{}\n", i * 11 % 1000))
            .collect();
        let start = Instant::now();
        assert!(!changes(&old, &new).is_empty());
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
    }
}
