//! Changes single lines of an overlay, and keeps everything else as the user
//! wrote it. Understands the blocks `&uart0 { … };`. What is written in other
//! ways stays, and a new block at the end overrides it.

use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub struct Edit {
    pub path: String,
    pub labels: Vec<String>,
    pub property: String,
    /// For example `current-speed = <9600>;`.
    pub statement: String,
    /// What set the property until now.
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
}

impl Edit {
    fn is_for(&self, target: &str) -> bool {
        let path = target.strip_prefix('{').and_then(|t| t.strip_suffix('}'));
        match path {
            Some(path) => path == self.path,
            None => self.labels.iter().any(|label| label == target),
        }
    }
}

/// `&target { … };` outside of all conditions.
#[derive(Debug)]
struct Block {
    target: String,
    statements: Vec<Range<usize>>,
    /// Where its `}` is.
    end: usize,
}

pub fn apply(text: &str, edit: &Edit, file: &Path) -> String {
    let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let hidden = mask(text);
    let blocks = blocks(&hidden, text);
    let own: Vec<_> = blocks.iter().filter(|b| edit.is_for(&b.target)).collect();
    let is_same = |range: &&Range<usize>| name(&hidden[(*range).clone()]) == edit.property;
    let present = own
        .iter()
        .flat_map(|block| &block.statements)
        .rfind(is_same);
    // The line that counts, if it is in this file.
    let line = edit.line.filter(|_| edit.file.as_deref() == Some(file));
    let counts = |range: &Range<usize>| {
        let first = text[..range.start].matches('\n').count() + 1;
        let last = first + text[range.clone()].matches('\n').count();
        line.is_none_or(|line| (first..=last).contains(&line))
    };
    match (present, own.last()) {
        (Some(range), _) if counts(range) => replaced(text, range.clone(), &edit.statement),
        (None, Some(block)) if line.is_none() => {
            let start = text[..block.end].trim_end().len();
            let indent = block
                .statements
                .last()
                .map_or("\t", |one| indent(text, one.start));
            let new = format!("{line_end}{indent}{}{line_end}", edit.statement);
            replaced(text, start..block.end, &new)
        }
        _ => {
            let target = match edit.labels.first() {
                Some(label) => label.clone(),
                None => format!("{{{}}}", edit.path),
            };
            append(text, &format!("&{target} {{\n\t{}\n}};\n", edit.statement))
        }
    }
}

/// Adds a block after an empty line.
pub fn append(text: &str, block: &str) -> String {
    let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let gap = match text {
        "" => "",
        text if text.ends_with('\n') => line_end,
        _ => &line_end.repeat(2),
    };
    format!("{text}{gap}{}", block.replace('\n', line_end))
}

fn replaced(text: &str, range: Range<usize>, new: &str) -> String {
    format!("{}{new}{}", &text[..range.start], &text[range.end..])
}

fn indent(text: &str, place: usize) -> &str {
    let line = &text[text[..place].rfind('\n').map_or(0, |end| end + 1)..place];
    if line.trim().is_empty() { line } else { "\t" }
}

/// `a = <1>;`, `a;` and `/delete-property/ a;` are all about `a`.
fn name(statement: &str) -> &str {
    let text = statement.trim_start_matches("/delete-property/").trim();
    let end = text.find(|c: char| c.is_whitespace() || c == '=' || c == ';');
    &text[..end.unwrap_or(text.len())]
}

/// Replaces comments, texts and lines of the preprocessor with spaces, so that
/// each place stays where it is. What a condition may leave out disappears too.
fn mask(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut conditions = 0_usize;
    let mut goes_on = false;
    let bare = without_comments(text);
    for line in bare.split_inclusive('\n') {
        let word = line.trim_start().strip_prefix('#').map(|rest| {
            let rest = rest.trim_start();
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
            &rest[..end.unwrap_or(rest.len())]
        });
        let is_directive = goes_on
            || matches!(
                word,
                Some(
                    "if" | "ifdef"
                        | "ifndef"
                        | "elif"
                        | "else"
                        | "endif"
                        | "define"
                        | "undef"
                        | "include"
                        | "error"
                        | "warning"
                        | "pragma"
                        | "line"
                )
            );
        if !goes_on {
            match word {
                Some("if" | "ifdef" | "ifndef") => conditions += 1,
                Some("endif") => conditions = conditions.saturating_sub(1),
                _ => {}
            }
        }
        goes_on = is_directive && line.trim_end().ends_with('\\');
        if is_directive || conditions > 0 {
            blank(line, &mut result);
        } else {
            result.push_str(line);
        }
    }
    result
}

/// Line ends stay, and each byte keeps its place.
fn blank(text: &str, result: &mut String) {
    for byte in text.bytes() {
        result.push(if byte == b'\n' { '\n' } else { ' ' });
    }
}

fn without_comments(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let length = if let Some(comment) = rest.strip_prefix("/*") {
            comment.find("*/").map_or(rest.len(), |end| end + 4)
        } else if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if first == '"' {
            quoted(rest)
        } else {
            result.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        };
        blank(&rest[..length], &mut result);
        rest = &rest[length..];
    }
    result
}

fn quoted(text: &str) -> usize {
    let mut is_escaped = false;
    for (place, letter) in text.char_indices().skip(1) {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '"' => return place + 1,
            _ => {}
        }
    }
    text.len()
}

/// `text` has the same places as `hidden`, and paths may have been hidden.
fn blocks(hidden: &str, text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut place = 0;
    while let Some(found) = hidden[place..].find(['&', '{']) {
        let start = place + found;
        if hidden.as_bytes()[start] == b'{' {
            place = closing(hidden, start + 1).0 + 1;
        } else if let Some((target, open)) = target(hidden, text, start + 1) {
            let (end, statements) = closing(hidden, open + 1);
            blocks.push(Block {
                target,
                statements,
                end,
            });
            place = end + 1;
        } else {
            place = start + 1;
        }
        if place >= hidden.len() {
            break;
        }
    }
    blocks
}

/// The name after `&`, and where its `{` is.
fn target(hidden: &str, text: &str, start: usize) -> Option<(String, usize)> {
    let rest = &hidden[start..];
    let end = if rest.starts_with('{') {
        rest.find('}')? + 1
    } else {
        rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')?
    };
    let after = &rest[end..];
    let open = after.find(|c: char| !c.is_whitespace())?;
    let is_block = after[open..].starts_with('{');
    is_block.then(|| (text[start..start + end].to_owned(), start + end + open))
}

/// Where the block that began before `start` ends, and its own statements.
fn closing(hidden: &str, start: usize) -> (usize, Vec<Range<usize>>) {
    let mut statements = Vec::new();
    let mut depth = 0_usize;
    let mut first = None;
    let mut has_block = false;
    for (offset, letter) in hidden[start..].char_indices() {
        let place = start + offset;
        match letter {
            '}' if depth == 0 => return (place, statements),
            '{' => {
                depth += 1;
                has_block = true;
            }
            '}' => depth -= 1,
            ';' if depth == 0 => {
                if let Some(first) = first.take().filter(|_| !has_block) {
                    statements.push(first..place + 1);
                }
                has_block = false;
            }
            _ if depth == 0 && first.is_none() && !letter.is_whitespace() => first = Some(place),
            _ => {}
        }
    }
    (hidden.len(), statements)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "/p/app.overlay";

    fn edit(statement: &str, line: Option<usize>) -> Edit {
        Edit {
            path: "/soc/uart@40".into(),
            labels: vec!["uart0".into(), "console".into()],
            property: name(statement).into(),
            statement: statement.into(),
            file: line.map(|_| FILE.into()),
            line,
        }
    }

    fn change(text: &str, statement: &str, line: Option<usize>) -> String {
        apply(text, &edit(statement, line), Path::new(FILE))
    }

    #[test]
    fn begins_a_block() {
        let new = change("", "speed = <1>;", None);
        assert_eq!(new, "&uart0 {\n\tspeed = <1>;\n};\n");
        let more = change("/* pins */", "speed = <1>;", None);
        assert_eq!(more, "/* pins */\n\n&uart0 {\n\tspeed = <1>;\n};\n");
        let nameless = Edit {
            labels: Vec::new(),
            ..edit("speed = <1>;", None)
        };
        let new = apply("", &nameless, Path::new(FILE));
        assert_eq!(new, "&{/soc/uart@40} {\n\tspeed = <1>;\n};\n");
    }

    #[test]
    fn changes_one_line_and_keeps_the_others() {
        let old = "// speed = <1>;\n&console {\n  text = \"} speed = <2>;\"; // }\n  speed = <3>; /* fast */\n  child { speed = <4>; };\n};\n&spi { speed = <5>; };\n";
        let new = change(old, "speed = <9>;", Some(4));
        assert_eq!(new, old.replace("<3>", "<9>"));
        let more = change(old, "parity = \"odd\";", None);
        let wanted = old.replace("<4>; };\n", "<4>; };\n  parity = \"odd\";\n");
        assert_eq!(more, wanted);
    }

    #[test]
    fn finds_a_block_by_its_path_and_a_deleted_property() {
        let old = "&{/soc/uart@40} {\n\t/delete-property/ flow;\n};\n";
        let new = change(old, "flow;", None);
        assert_eq!(new, "&{/soc/uart@40} {\n\tflow;\n};\n");
        assert_eq!(change(&new, "/delete-property/ flow;", Some(2)), old);
    }

    #[test]
    fn does_not_write_into_conditions_or_other_forms() {
        let block = "\n&uart0 {\n\tspeed = <9>;\n};\n";
        let condition = "#ifdef FAST\n&uart0 {\n\tspeed = <3>;\n};\n#endif\n";
        let new = change(condition, "speed = <9>;", Some(3));
        assert_eq!(new, format!("{condition}{block}"));
        let nested = "/ {\n\tsoc {\n\t\tuart@40 {\n\t\t\tspeed = <3>;\n\t\t};\n\t};\n};\n";
        let new = change(nested, "speed = <9>;", Some(4));
        assert_eq!(new, format!("{nested}{block}"));
    }

    #[test]
    fn keeps_line_ends_of_windows_and_survives_broken_files() {
        let new = change("&uart0 {\r\n\ta;\r\n};\r\n", "speed = <9>;", None);
        assert_eq!(new, "&uart0 {\r\n\ta;\r\n\tspeed = <9>;\r\n};\r\n");
        for broken in [
            "&uart0 {",
            "&",
            "&{/a",
            "\"",
            "/*",
            "}",
            "&uart0 { a",
            "#if\n&è {",
        ] {
            assert!(change(broken, "speed = <9>;", None).contains("speed = <9>;"));
        }
    }
}
