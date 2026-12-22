//! Colours for files that belong to firmware and that the editor does not know.

use tree_sitter::Language;
use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_linkerscript() -> *const ();
}

// SAFETY: this function was generated for exactly this use.
const LINKER_SCRIPT: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_linkerscript) };

/// A language with the query that names the parts to colour. The theme must know
/// the names: it has none for labels and directives.
pub struct Grammar {
    pub name: &'static str,
    pub language: Language,
    pub highlights: &'static str,
}

pub fn all() -> [Grammar; 2] {
    [
        Grammar {
            name: "asm",
            language: tree_sitter_asm::LANGUAGE.into(),
            highlights: include_str!("asm.scm"),
        },
        Grammar {
            name: "linker",
            language: LINKER_SCRIPT.into(),
            highlights: include_str!("linker.scm"),
        },
    ]
}

#[cfg(test)]
mod tests {
    use tree_sitter::{Parser, Query, QueryCursor, StreamingIterator as _};

    use super::*;

    /// The colour of each marked part of a text.
    fn colors(name: &str, text: &str) -> Vec<(String, String)> {
        let grammar = all().into_iter().find(|one| one.name == name).unwrap();
        let mut parser = Parser::new();
        parser.set_language(&grammar.language).unwrap();
        let tree = parser.parse(text, None).unwrap();
        let query = Query::new(&grammar.language, grammar.highlights).unwrap();
        let mut cursor = QueryCursor::new();
        let mut found = cursor.captures(&query, tree.root_node(), text.as_bytes());
        let mut colors = Vec::new();
        while let Some((part, index)) = found.next() {
            let capture = part.captures()[*index];
            let color = query.capture_names()[capture.index as usize];
            colors.push((text[capture.node.byte_range()].into(), color.into()));
        }
        colors
    }

    fn has(colors: &[(String, String)], text: &str, color: &str) -> bool {
        colors.iter().any(|(t, c)| t == text && c == color)
    }

    #[test]
    fn colors_a_startup_file() {
        let text = "  .syntax unified\n  .global g_pfnVectors\n\
                    Reset_Handler:\n  ldr sp, =_estack /* the stack */\n  movs r3, #0\n  \
                    bl SystemInit\n";
        let colors = colors("asm", text);
        for (text, color) in [
            (".syntax", "type"),
            ("Reset_Handler", "function"),
            ("ldr", "keyword"),
            ("sp", "variable.special"),
            ("r3", "variable.special"),
            ("/* the stack */", "comment"),
        ] {
            assert!(has(&colors, text, color), "{text}: {colors:?}");
        }
        assert!(!has(&colors, "SystemInit", "variable.special"));
    }

    #[test]
    fn colors_a_linker_script() {
        let text = include_str!("../../../firmware/demo/stm32f407.ld");
        let colors = colors("linker", text);
        for (text, color) in [
            ("MEMORY", "keyword"),
            ("FLASH", "type"),
            ("KEEP", "function"),
            (".text", "type"),
            ("0x08000000", "number"),
        ] {
            assert!(has(&colors, text, color), "{text}: {colors:?}");
        }
    }
}
