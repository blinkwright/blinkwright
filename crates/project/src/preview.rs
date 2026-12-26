//! Passive file previews from a text snapshot. No HTML renderer, link navigation or external resources.
use crate::{hex, link_map, linker};
use markdown::mdast::Node;
use serde::Serialize;
use std::{collections::HashMap, fs, io::Read, path::Path};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    Heading {
        depth: u8,
        text: String,
    },
    Text {
        text: String,
    },
    Code {
        text: String,
    },
    Segment {
        address: u32,
        length: usize,
        gap: u64,
        sample: String,
        /// Its first record, counted from 1.
        line: usize,
    },
    /// A record of an Intel HEX file that cannot be read.
    Damaged {
        line: usize,
        problem: String,
    },
    Compiler(crate::compiler::Options),
    Region(linker::Region),
    Bank(linker::BankSummary),
    Placement(linker::ram::Placement),
    MapRegion(link_map::RegionUsage),
    MapSection(link_map::OutputSection),
    MapRegionChange(link_map::RegionChange),
    MapSectionChange(link_map::SectionChange),
}

impl Block {
    pub fn label(&self) -> String {
        match self {
            Self::Text { text } | Self::Heading { text, .. } | Self::Code { text } => text.clone(),
            Self::Segment {
                address,
                length,
                gap,
                sample,
                ..
            } => format!("{address:#010X}   {length} bytes   gap {gap}   {sample}"),
            Self::Damaged { line, problem } => format!("Line {line}   {problem}"),
            Self::Region(r) => format!(
                "{} ({})   {:#010X} – {:#010X}   {} bytes\n{}",
                r.name,
                r.attributes,
                r.origin,
                r.last,
                r.length,
                r.check().err().unwrap_or_else(|| r.limits())
            ),
            Self::Compiler(o) => serde_json::json!(o).to_string(),
            Self::Bank(bank) => bank.label(),
            Self::Placement(p) => p.label(),
            Self::MapRegion(region) => region.label(),
            Self::MapSection(section) => section.label(),
            Self::MapRegionChange(change) => change.label(),
            Self::MapSectionChange(change) => change.label(),
        }
    }
}

pub fn title(path: &Path) -> Option<&'static str> {
    if path.file_name().is_some_and(|s| s == "CMakeLists.txt") {
        return Some("Build options");
    }
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "md" | "markdown" => Some("Markdown preview"),
        "hex" | "ihex" => Some("Intel HEX segments"),
        "ld" => Some("Memory regions"),
        "map" => Some("Linker map"),
        _ => None,
    }
}

pub fn read(path: &Path) -> Result<String, String> {
    if title(path).is_none() || !path.is_file() {
        return Err(
            "Choose a starter CMakeLists.txt, Markdown, Intel HEX, .ld or GNU ld .map file.".into(),
        );
    }
    let mut source = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(16 * 1024 * 1024 + 1).read_to_string(&mut source))
        .map_err(|e| storage::explain(&e))?;
    if source.len() > 16 * 1024 * 1024 {
        return Err("Choose a file up to 16 MiB.".into());
    }
    Ok(source)
}

pub fn linker_draft(
    path: &Path,
    text: &str,
    name: &str,
    origin: &str,
    length: &str,
) -> Result<String, String> {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("ld"))
    {
        return Err("Choose a GNU .ld file.".into());
    }
    linker::change_for_file(path, text, name, origin, length)
}

pub fn reserve_draft(
    path: &Path,
    text: &str,
    name: &str,
    origin: &str,
    length: &str,
) -> Result<String, String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ld"))
    {
        return Err("Choose a GNU .ld file.".into());
    }
    linker::reserve(path, text, name, origin, length)
}

pub fn blocks(path: &Path, source: &str) -> Result<Vec<Block>, String> {
    if path.file_name().is_some_and(|s| s == "CMakeLists.txt") {
        return Ok(vec![Block::Compiler(crate::compiler::read(path, source)?)]);
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let result = match ext.as_str() {
        "ld" => {
            let (regions, banks) = linker::memory_map(path, source)?;
            let placement = linker::ram::placement(source, &regions).ok();
            regions
                .into_iter()
                .map(Block::Region)
                .chain(banks.into_iter().map(Block::Bank))
                .chain(placement.map(Block::Placement))
                .collect()
        }
        "map" => {
            let map = link_map::parse(source)?;
            let mut rows: Vec<_> = map
                .regions
                .into_iter()
                .map(|r| Block::MapRegion(link_map::RegionUsage::new(r, &map.sections)))
                .collect();
            rows.extend(map.sections.into_iter().map(Block::MapSection));
            rows
        }
        "hex" | "ihex" => {
            if source.len() > 16 * 1024 * 1024 {
                return Err("Choose a HEX file up to 16 MiB.".into());
            }
            let records = hex::records(source);
            let damaged = records.iter().filter_map(|record| {
                let (line, problem) = (record.line, record.problem.clone()?);
                Some(Block::Damaged { line, problem })
            });
            let damaged: Vec<_> = damaged.take(2048).collect();
            if !damaged.is_empty() {
                return Ok(damaged);
            }
            let lines: HashMap<_, _> = records
                .iter()
                .filter(|record| record.length > 0)
                .filter_map(|record| Some((record.address?, record.line)))
                .collect();
            let mut end = None;
            let mut rows = Vec::new();
            let mut parts = probe::image::from_hex(source)?;
            parts.sort_unstable_by_key(|part| part.address);
            for part in parts.into_iter().take(2049) {
                let addr = u64::from(part.address);
                let gap = addr - end.unwrap_or(addr);
                let sample = part
                    .data
                    .iter()
                    .take(12)
                    .map(|b| format!("{b:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                rows.push(Block::Segment {
                    address: part.address,
                    length: part.data.len(),
                    gap,
                    sample,
                    line: lines.get(&part.address).copied().unwrap_or(1),
                });
                end = Some(addr + part.data.len() as u64);
            }
            rows
        }
        "md" | "markdown" => markdown(source)?,
        _ => {
            return Err("Choose a starter CMakeLists.txt, Markdown, Intel HEX or .ld file.".into());
        }
    };
    if result.len() > 2048 {
        return Err("Too many sections to preview. Use the source editor.".into());
    }
    Ok(result)
}

pub fn compare_maps(before: &Path, text: &str, after: &Path) -> Result<Vec<Block>, String> {
    if [before, after].iter().any(|path| {
        !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("map"))
    }) {
        return Err("Choose two GNU ld .map files.".into());
    }
    let (regions, sections) =
        link_map::compare(link_map::parse(text)?, link_map::parse(&read(after)?)?);
    let blocks: Vec<_> = regions
        .into_iter()
        .map(Block::MapRegionChange)
        .chain(sections.into_iter().map(Block::MapSectionChange))
        .collect();
    if blocks.len() > 2048 {
        return Err("Too many changes to preview. Compare the map files as source.".into());
    }
    Ok(blocks)
}

fn markdown(source: &str) -> Result<Vec<Block>, String> {
    if source.len() > 256 * 1024 {
        return Err("Preview supports Markdown up to 256 KiB. Use the source editor.".into());
    }
    let doc =
        markdown::to_mdast(source, &markdown::ParseOptions::gfm()).map_err(|e| e.to_string())?;
    let mut rows = vec![];
    for node in doc.children().into_iter().flatten() {
        match node {
            Node::Heading(h) => rows.push(Block::Heading {
                depth: h.depth,
                text: node.to_string(),
            }),
            Node::Code(c) => rows.push(Block::Code {
                text: c.value.clone(),
            }),
            Node::List(items) => list(items, 0, &mut rows),
            Node::Table(rows_of_table) => rows.push(Block::Code {
                text: table(&rows_of_table.children),
            }),
            Node::ThematicBreak(_) => rows.push(Block::Text {
                text: "────────────".into(),
            }),
            _ => rows.push(Block::Text { text: plain(node) }),
        }
    }
    Ok(rows)
}

/// Lists in lists are indented.
fn list(list: &markdown::mdast::List, depth: usize, rows: &mut Vec<Block>) {
    for (index, item) in list.children.iter().enumerate() {
        let Node::ListItem(item) = item else { continue };
        let mut mark = match (item.checked, list.ordered) {
            (Some(true), _) => "☑".into(),
            (Some(false), _) => "☐".into(),
            (None, true) => format!("{}.", list.start.unwrap_or(1) as usize + index),
            (None, false) => "•".into(),
        };
        for node in &item.children {
            match node {
                Node::List(inner) => self::list(inner, depth + 1, rows),
                Node::Code(code) => rows.push(Block::Code {
                    text: code.value.clone(),
                }),
                _ => rows.push(Block::Text {
                    // Further paragraphs of the item have no mark.
                    text: format!(
                        "{}{} {}",
                        "\u{2003}".repeat(depth),
                        std::mem::replace(&mut mark, "\u{2003}".into()),
                        plain(node)
                    ),
                }),
            }
        }
    }
}

/// Columns of the same width, for a font whose letters have one width.
fn table(rows: &[Node]) -> String {
    let cells = |row: &Node| -> Vec<String> {
        let cells = row.children().into_iter().flatten();
        cells.map(plain).collect()
    };
    let rows: Vec<_> = rows.iter().map(cells).collect();
    let width = |column: usize| {
        let cells = rows.iter().filter_map(|row| row.get(column));
        cells.map(|cell| cell.chars().count()).max().unwrap_or(0)
    };
    let line = |row: &Vec<String>| {
        let cells = row.iter().enumerate();
        let cells = cells.map(|(column, cell)| format!("{cell:<0$}", width(column)));
        cells
            .collect::<Vec<_>>()
            .join("  │  ")
            .trim_end()
            .to_owned()
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The text without marks. A picture is only named, because nothing is loaded.
fn plain(node: &Node) -> String {
    match node {
        Node::Image(image) if image.alt.is_empty() => "[picture]".into(),
        Node::Image(image) => format!("[picture: {}]", image.alt),
        Node::Break(_) => "\n".into(),
        _ => match node.children() {
            Some(children) => {
                let is_block = |node: &Node| matches!(node, Node::Paragraph(_) | Node::List(_));
                let between = if children.iter().any(is_block) {
                    "\n"
                } else {
                    ""
                };
                children.iter().map(plain).collect::<Vec<_>>().join(between)
            }
            None => node.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_passive_blocks_and_sparse_segments() {
        let md = blocks(
            Path::new("notes.md"),
            "# Demo\n\n- [Item](https://example.com)\n\n```c\nmain();\n```",
        )
        .unwrap();
        assert_eq!(
            md.iter().map(Block::label).collect::<Vec<_>>(),
            ["Demo", "• Item", "main();"]
        );
        let md = blocks(
            Path::new("notes.md"),
            "1. Wire **PA5**\n   - [x] LED\n   - [ ] `UART`\n2. Run\n\n\
             | Pin | Use |\n|---|---|\n| PA5 | LED |\n| B1 | Key |\n\n\
             > Note\n\n![Board](https://example.com/a.png)\n",
        )
        .unwrap();
        assert_eq!(
            md.iter().map(Block::label).collect::<Vec<_>>(),
            [
                "1. Wire PA5",
                "\u{2003}☑ LED",
                "\u{2003}☐ UART",
                "2. Run",
                "Pin  │  Use\nPA5  │  LED\nB1   │  Key",
                "Note",
                "[picture: Board]"
            ]
        );
        let hex = blocks(
            Path::new("fw.hex"),
            ":020000040800F2\n:0400100001020304E2\n:0100200007D8\n:00000001FF",
        )
        .unwrap();
        assert!(matches!(
            hex[1],
            Block::Segment {
                address: 0x08000020,
                gap: 12,
                line: 3,
                ..
            }
        ));
        let damaged = blocks(Path::new("fw.hex"), ":020000040800F3\n:00000001FF").unwrap();
        assert!(matches!(damaged[..], [Block::Damaged { line: 1, .. }]));
    }
}
