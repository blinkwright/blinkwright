//! Passive file previews from a text snapshot. No HTML renderer, link navigation or external resources.
use crate::linker;
use markdown::mdast::Node;
use serde::Serialize;
use std::{fs, io::Read, path::Path};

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
    },
    Region(linker::Region),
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
            } => format!("{address:#010X}   {length} bytes   gap {gap}   {sample}"),
            Self::Region(r) => format!(
                "{} ({})   {:#010X} – {:#010X}   {} bytes\n{}",
                r.name,
                r.attributes,
                r.origin,
                r.last,
                r.length,
                r.limits()
            ),
        }
    }
}

pub fn title(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "md" | "markdown" => Some("Markdown preview"),
        "hex" | "ihex" => Some("Intel HEX segments"),
        "ld" => Some("Memory regions"),
        _ => None,
    }
}

pub fn read(path: &Path) -> Result<String, String> {
    if title(path).is_none() || !path.is_file() {
        return Err("Choose a Markdown, Intel HEX or .ld file.".into());
    }
    let mut source = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(16 * 1024 * 1024 + 1).read_to_string(&mut source))
        .map_err(|e| e.to_string())?;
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
    let draft = linker::change(text, name, origin, length)?;
    for region in linker::for_file(path, &draft)? {
        region.check()?;
    }
    Ok(draft)
}

pub fn blocks(path: &Path, source: &str) -> Result<Vec<Block>, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let result = match ext.as_str() {
        "ld" => linker::for_file(path, source)?
            .into_iter()
            .map(Block::Region)
            .collect(),
        "hex" | "ihex" => {
            if source.len() > 16 * 1024 * 1024 {
                return Err("Choose a HEX file up to 16 MiB.".into());
            }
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
                });
                end = Some(addr + part.data.len() as u64);
            }
            rows
        }
        "md" | "markdown" => markdown(source)?,
        _ => return Err("Choose a Markdown, Intel HEX or .ld file.".into()),
    };
    if result.len() > 2048 {
        return Err("Too many sections to preview. Use the source editor.".into());
    }
    Ok(result)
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
            Node::List(list) => {
                for (index, item) in list.children.iter().enumerate() {
                    let mark = if list.ordered {
                        format!("{}.", list.start.unwrap_or(1) as usize + index)
                    } else {
                        "•".into()
                    };
                    rows.push(Block::Text {
                        text: format!("{mark} {}", item.to_string()),
                    })
                }
            }
            Node::Table(t) => {
                for row in &t.children {
                    let cells = row
                        .children()
                        .into_iter()
                        .flatten()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>();
                    rows.push(Block::Code {
                        text: cells.join("   |   "),
                    });
                }
            }
            Node::ThematicBreak(_) => rows.push(Block::Text {
                text: "────────────".into(),
            }),
            _ => rows.push(Block::Text {
                text: node.to_string(),
            }),
        }
    }
    Ok(rows)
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
                ..
            }
        ));
    }
}
