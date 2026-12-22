//! Exact input section matches. RAM buffers deliberately have no startup copy or clear.
use super::{Region, for_file, ram};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub name: String,
    pub region: String,
}

const LIMIT: usize = 32;
const INVALID: &str = "Use a unique section name such as .samples or .lookup_table. Leave standard sections to the starter.";

fn validate(name: &str) -> Result<(), String> {
    let id = name.strip_prefix('.').ok_or(INVALID)?;
    if id.len() > 48
        || !id.starts_with(|c: char| c.is_ascii_alphabetic())
        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || [
            "data",
            "bss",
            "text",
            "rodata",
            "vectors",
            "ARM",
            "bw_",
            "debug",
            "init",
            "fini",
            "stack",
            "heap",
            "comment",
            "got",
            "rel",
            "symtab",
            "strtab",
            "eh_frame",
            "noinit",
            "ctors",
            "dtors",
            "sdata",
            "sbss",
            "note",
            "plt",
            "tdata",
            "tbss",
            "group",
            "gnu",
            "zdebug",
            "stab",
            "isr_vector",
        ]
        .iter()
        .any(|prefix| id.starts_with(prefix))
    {
        return Err(INVALID.into());
    }
    Ok(())
}

impl Section {
    fn line(&self) -> String {
        let mode = if self.region == "FLASH" {
            ""
        } else {
            " (NOLOAD)"
        };
        format!(
            "    {}{} : ALIGN(4) {{ KEEP(*({})) }} > {}\n",
            self.name, mode, self.name, self.region
        )
    }
}

pub(super) fn parse(text: &str) -> Result<(Vec<Section>, usize), String> {
    let mut list = Vec::new();
    let mut offset = 0;
    while text[offset..].starts_with("    .") {
        let line = text[offset..].lines().next().unwrap();
        let name = line.split_whitespace().next().ok_or(INVALID)?;
        validate(name)?;
        let region = line.rsplit_once(" > ").ok_or(INVALID)?.1;
        let item = Section {
            name: name.into(),
            region: region.into(),
        };
        let expected = item.line();
        if list.len() >= LIMIT
            || list.iter().any(|s: &Section| s.name == name)
            || !text[offset..].starts_with(&expected)
        {
            return Err("Review the custom output sections in the source editor.".into());
        }
        offset += expected.len();
        list.push(item);
    }
    Ok((list, offset))
}

pub(super) fn allowed(region: &Region) -> bool {
    region.name == "FLASH"
        && region.attributes.contains('r')
        && !region.attributes.contains('!')
        && region.bank.as_ref().is_some_and(|b| b.name == "FLASH")
        && region.check().is_ok()
}

/// An absent destination explicitly removes an existing rule.
pub fn draft(
    path: &Path,
    source: &str,
    name: &str,
    destination: Option<&str>,
) -> Result<String, String> {
    validate(name)?;
    let regions = for_file(path, source)?;
    for r in &regions {
        r.check()?;
    }
    let choices = ram::placement(source, &regions)?;
    let mut items = choices.custom;
    let index = items.iter().position(|s| s.name == name);
    match destination {
        None => {
            items.remove(index.ok_or("Choose an existing custom section to remove.")?);
        }
        Some(region) => {
            if !choices.custom_targets.iter().any(|s| s == region) {
                return Err("Choose FLASH for constants or a writable RAM region for uninitialized buffers.".into());
            }
            let item = Section {
                name: name.into(),
                region: region.into(),
            };
            if let Some(i) = index {
                if (items[i].region == "FLASH") != (region == "FLASH") {
                    return Err("Changing storage type can discard initial values. Remove the section first and review its C declaration.".into());
                }
                items[i] = item;
            } else {
                if items.len() >= LIMIT {
                    return Err("Use the source editor for more than 32 custom sections.".into());
                }
                items.push(item);
            }
        }
    }
    let mut text = source.replace("\r\n", "\n");
    let span = ram::custom_span(&text)?;
    text.replace_range(span, &items.iter().map(Section::line).collect::<String>());
    ram::restore_endings(source, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_sections_survive_other_edits_and_reject_modified_rules() {
        let root = crate::tests::folder("custom-sections");
        let project = crate::create_project(&root, "device", "stm32f407vg").unwrap();
        let path = project.join("memory.ld");
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        let buffer = draft(&path, &source, ".samples", Some("RAM")).unwrap();
        assert_eq!(draft(&path, &buffer, ".samples", None).unwrap(), source);
        let moved = draft(&path, &buffer, ".samples", Some("CCMRAM")).unwrap();
        let rom = draft(&path, &moved, ".lookup", Some("FLASH")).unwrap();
        let placed = ram::place(&path, &rom, "CCMRAM", "RAM").unwrap();
        let heap = ram::draft(&path, &placed, "1K", "2K").unwrap();
        assert_eq!(heap.matches("KEEP(*(.samples))").count(), 1);
        assert!(heap.contains("KEEP(*(.lookup)) } > FLASH\r\n"));
        assert!(heap.contains("KEEP(*(.samples)) } > CCMRAM"));
        assert!(draft(&path, &buffer, ".samples", Some("FLASH")).is_err());
        assert!(
            draft(
                &path,
                &buffer.replace("ALIGN(4)", "ALIGN(8)"),
                ".samples",
                None
            )
            .is_err()
        );
        for name in [
            ".data",
            ".text_extra",
            ".rodata",
            ".bw_heap",
            ".foo*",
            ".a) } > FLASH",
            "bad",
        ] {
            assert!(draft(&path, &source, name, Some("RAM")).is_err());
        }
        assert!(draft(&path, &source, ".samples", Some("BOOT")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
