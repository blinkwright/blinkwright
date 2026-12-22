//! Commands for whole lines: comment, move and duplicate.

use std::{ops::Range, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCommand {
    Comment,
    MoveUp,
    MoveDown,
    Duplicate,
}

/// One change of a text, and what is selected after it. In bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

/// How a comment begins and ends. The end is empty if it is the end of the line.
type Comment = (&'static str, &'static str);

/// `None` for files without comments, such as JSON.
pub fn comment_of(path: &Path) -> Option<Comment> {
    const HASH: Comment = ("#", "");
    let name = path.file_name()?.to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    match &*extension {
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" => Some(("//", "")),
        "dts" | "dtsi" | "overlay" => Some(("//", "")),
        "s" | "S" | "ld" | "lds" => Some(("/*", "*/")),
        "cmake" | "toml" | "yaml" | "yml" | "py" | "sh" | "conf" | "cfg" | "mk" => Some(HASH),
        _ if name.starts_with("Kconfig") || name.starts_with("sdkconfig") => Some(HASH),
        _ if ["CMakeLists.txt", "Makefile", ".gitignore"].contains(&&*name) => Some(HASH),
        _ => None,
    }
}

/// `None` if there is nothing to do, such as at the end of the file.
pub fn edit(
    text: &str,
    selection: Range<usize>,
    command: LineCommand,
    comment: Option<Comment>,
) -> Option<Edited> {
    let lines = lines(text, &selection);
    match command {
        LineCommand::Comment => Some(toggle(text, lines, selection, comment?)),
        LineCommand::MoveUp => move_up(text, lines, selection),
        LineCommand::MoveDown => move_down(text, lines, selection),
        LineCommand::Duplicate => Some(duplicate(text, lines, selection)),
    }
}

/// The selected lines, without the end of the last one.
fn lines(text: &str, selection: &Range<usize>) -> Range<usize> {
    let start = line_start(text, selection.start);
    let mut end = selection.end;
    // A selection up to the start of a line does not mean this line.
    if end > selection.start && text[..end].ends_with('\n') {
        end -= 1;
    }
    start..line_end(text, end).max(start)
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |end| end + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    let end = text[at..].find('\n').map_or(text.len(), |next| at + next);
    end - usize::from(text[..end].ends_with('\r'))
}

fn line_break(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn moved(selection: Range<usize>, by: isize) -> Range<usize> {
    selection.start.saturating_add_signed(by)..selection.end.saturating_add_signed(by)
}

fn move_up(text: &str, lines: Range<usize>, selection: Range<usize>) -> Option<Edited> {
    let before = text[..lines.start].strip_suffix('\n')?;
    let before = before.strip_suffix('\r').unwrap_or(before);
    let start = line_start(text, before.len());
    let between = &text[before.len()..lines.start];
    let by = (lines.start - start) as isize;
    Some(Edited {
        text: [&text[lines.clone()], between, &before[start..]].concat(),
        range: start..lines.end,
        selection: moved(selection.start..selection.end.min(lines.end), -by),
    })
}

fn move_down(text: &str, lines: Range<usize>, selection: Range<usize>) -> Option<Edited> {
    let next = lines.end + text[lines.end..].find('\n')? + 1;
    let end = line_end(text, next);
    let between = &text[lines.end..next];
    let by = end - lines.end;
    Some(Edited {
        text: [&text[next..end], between, &text[lines.clone()]].concat(),
        range: lines.start..end,
        selection: moved(selection.start..selection.end.min(lines.end), by as isize),
    })
}

fn duplicate(text: &str, lines: Range<usize>, selection: Range<usize>) -> Edited {
    let copy = [line_break(text), &text[lines.clone()]].concat();
    let selection = selection.start..selection.end.min(lines.end);
    Edited {
        range: lines.end..lines.end,
        selection: moved(selection, copy.len() as isize),
        text: copy,
    }
}

fn toggle(text: &str, lines: Range<usize>, selection: Range<usize>, comment: Comment) -> Edited {
    let (begin, end) = comment;
    let old: Vec<&str> = text[lines.clone()].split('\n').collect();
    let is_blank = |line: &&&str| line.trim().is_empty();
    let filled = || old.iter().filter(|line| !is_blank(line));
    let is_comment = |line: &&str| {
        let line = line.trim();
        line.starts_with(begin) && line.ends_with(end)
    };
    let remove = filled().count() > 0 && filled().all(is_comment);
    let indent = |line: &&str| line.len() - line.trim_start().len();
    // Lines of a block get their signs below each other.
    let column = filled().map(indent).min().unwrap_or(0);
    let single = old.len() == 1;
    let new = old.iter().map(|line| {
        if is_blank(&line) && !single {
            return (*line).to_owned();
        }
        let content = line.trim_end_matches('\r');
        let line_end = &line[content.len()..];
        if remove {
            let at = indent(line);
            let rest = &content[at + begin.len()..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            let rest = rest.trim_end().strip_suffix(end).unwrap_or(rest);
            let rest = if end.is_empty() {
                rest
            } else {
                rest.trim_end()
            };
            return [&content[..at], rest, line_end].concat();
        }
        let column = column.min(content.len());
        let (space, code) = content.split_at(column);
        let end = if end.is_empty() {
            ""
        } else {
            &format!(" {end}")
        };
        [space, begin, " ", code, end, line_end].concat()
    });
    let new = new.collect::<Vec<_>>().join("\n");
    let selection = if selection.is_empty() {
        let at = selection.start - lines.start;
        let first = indent(&old[0]);
        // The cursor stays at the same letter.
        let from_end = lines.len() - at;
        let at = match () {
            _ if at < first => at,
            _ if remove => (new.len() + end.len()).saturating_sub(from_end).max(first),
            _ => at + begin.len() + 1,
        };
        let at = lines.start + at.min(new.len());
        at..at
    } else {
        lines.start..lines.start + new.len()
    };
    Edited {
        range: lines,
        text: new,
        selection,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Option<Comment> = Some(("//", ""));

    /// `[` and `]` in the text mark the selection, or `|` the cursor.
    fn run(marked: &str, command: LineCommand, comment: Option<Comment>) -> Option<String> {
        let start = marked.find(['[', '|']).unwrap();
        let end = marked.find(']').map_or(start, |end| end - 1);
        let text = marked.replace(['[', ']', '|'], "");
        let edited = edit(&text, start..end, command, comment)?;
        let mut new = text;
        new.replace_range(edited.range, &edited.text);
        let Range { start, end } = edited.selection;
        if start == end {
            new.insert(start, '|');
        } else {
            new.insert(end, ']');
            new.insert(start, '[');
        }
        Some(new)
    }

    #[test]
    fn comments_and_back() {
        let both = |plain: &str, commented: &str, comment| {
            let there = run(plain, LineCommand::Comment, comment).unwrap();
            assert_eq!(there, commented);
            assert_eq!(
                run(commented, LineCommand::Comment, comment).unwrap(),
                plain
            );
        };
        both("a;\n  b(|);\n", "a;\n  // b(|);\n", C);
        both("[  a;\n\n    b;]\n", "[  // a;\n\n  //   b;]\n", C);
        both("[  a;\r\n  b;]\r\n", "[  // a;\r\n  // b;]\r\n", C);
        both("|set(a b)", "# |set(a b)", Some(("#", "")));
        let linker = Some(("/*", "*/"));
        both("[  . = 4;\r\n  b]", "[  /* . = 4; */\r\n  /* b */]", linker);
        // One line without a comment makes all of them comments.
        let mixed = run("[// a\nb]", LineCommand::Comment, C).unwrap();
        assert_eq!(mixed, "[// // a\n// b]");
        assert_eq!(run("|{}", LineCommand::Comment, None), None);
    }

    #[test]
    fn moves_and_duplicates() {
        use LineCommand::{Duplicate, MoveDown, MoveUp};
        for (command, before, after) in [
            (MoveDown, "a|a\nb\nc", "b\na|a\nc"),
            (MoveUp, "a\nb\nc|c", "a\nc|c\nb"),
            // The last line has no end, and the others have one of Windows.
            (MoveDown, "a\r\nb|\r\nc", "a\r\nc\r\nb|"),
            (MoveUp, "a\r\n[b\r\nc]", "[b\r\nc]\r\na"),
            (MoveUp, "a\n[b\n]c", "[b]\na\nc"),
            (Duplicate, "x\na|b\ny", "x\nab\na|b\ny"),
            (Duplicate, "[a\r\nb]", "a\r\nb\r\n[a\r\nb]"),
        ] {
            assert_eq!(run(before, command, C).unwrap(), after, "{command:?}");
        }
        assert_eq!(run("a|\nb", MoveUp, C), None);
        assert_eq!(run("a\nb|", MoveDown, C), None);
    }

    #[test]
    fn knows_the_comments_of_firmware_files() {
        let of = |name: &str| comment_of(Path::new(name));
        assert_eq!(of("src/main.c"), C);
        assert_eq!(of("stm32.ld"), Some(("/*", "*/")));
        assert_eq!(of("CMakeLists.txt"), Some(("#", "")));
        assert_eq!(of("CMakePresets.json"), None);
    }
}
