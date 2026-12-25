//! Functions, types and variables, as the lists for jumping to them show them.

use std::{
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use gpui_kit::{
    assets::IconName,
    component::{Icon, input::Position},
};
use language::{
    lsp_types::{
        DocumentSymbol, DocumentSymbolResponse, Location, OneOf, Range, SymbolKind,
        WorkspaceSymbolResponse,
    },
    uri_to_path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Variable,
    Type,
    /// A part of a type, a macro, a namespace.
    Other,
}

impl Kind {
    pub fn of(kind: SymbolKind) -> Self {
        match kind {
            SymbolKind::FUNCTION
            | SymbolKind::METHOD
            | SymbolKind::CONSTRUCTOR
            | SymbolKind::OPERATOR => Self::Function,
            SymbolKind::VARIABLE | SymbolKind::CONSTANT => Self::Variable,
            SymbolKind::CLASS
            | SymbolKind::STRUCT
            | SymbolKind::ENUM
            | SymbolKind::INTERFACE
            | SymbolKind::TYPE_PARAMETER => Self::Type,
            _ => Self::Other,
        }
    }

    pub fn icon(self) -> Icon {
        Icon::new(match self {
            Self::Function => IconName::SquareFunction,
            Self::Variable => IconName::Variable,
            Self::Type => IconName::Braces,
            Self::Other => IconName::ChevronRight,
        })
    }
}

/// A name in a file or in the project.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    /// With the type around it, such as `motor_t.speed`.
    pub name: String,
    /// The type, or the parameters of a function.
    pub detail: String,
    pub kind: Kind,
    pub path: PathBuf,
    pub start: Position,
    /// All its lines, from the type to the closing brace.
    pub rows: RangeInclusive<u32>,
    /// Of a function: it has its code here, and is not only declared.
    pub is_body: bool,
}

/// What clangd tells about one file, in the order of the file.
pub fn of_file(path: &Path, text: &str, answer: Option<DocumentSymbolResponse>) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    match answer {
        Some(DocumentSymbolResponse::Nested(all)) => {
            let lines: Vec<&str> = text.lines().collect();
            collect(all, "", path, &lines, &mut symbols);
        }
        Some(DocumentSymbolResponse::Flat(all)) => {
            symbols.extend(all.into_iter().map(|symbol| Symbol {
                name: symbol.name,
                detail: String::new(),
                kind: Kind::of(symbol.kind),
                path: path.to_owned(),
                start: symbol.location.range.start,
                rows: rows(symbol.location.range),
                is_body: true,
            }));
        }
        None => {}
    }
    symbols
}

fn collect(
    all: Vec<DocumentSymbol>,
    around: &str,
    path: &Path,
    lines: &[&str],
    symbols: &mut Vec<Symbol>,
) {
    for symbol in all {
        let name = match around {
            "" => symbol.name,
            around => format!("{around}.{}", symbol.name),
        };
        symbols.push(Symbol {
            name: name.clone(),
            detail: symbol.detail.unwrap_or_default(),
            kind: Kind::of(symbol.kind),
            path: path.to_owned(),
            start: symbol.selection_range.start,
            rows: rows(symbol.range),
            is_body: ends_with_brace(symbol.range.end, lines),
        });
        collect(
            symbol.children.unwrap_or_default(),
            &name,
            path,
            lines,
            symbols,
        );
    }
}

fn rows(range: Range) -> RangeInclusive<u32> {
    range.start.line..=range.end.line
}

fn ends_with_brace(end: Position, lines: &[&str]) -> bool {
    let line = lines.get(end.line as usize).copied().unwrap_or_default();
    let last = (end.character as usize).checked_sub(1);
    // clangd counts like the editor, in units of UTF-16.
    let last = last.and_then(|at| line.encode_utf16().nth(at));
    last == Some(u16::from(b'}'))
}

/// The functions of a file. In a header, which has no code, all declarations.
pub fn functions(mut symbols: Vec<Symbol>) -> Vec<Symbol> {
    symbols.retain(|symbol| symbol.kind == Kind::Function);
    if symbols.iter().any(|symbol| symbol.is_body) {
        symbols.retain(|symbol| symbol.is_body);
    }
    symbols
}

/// The function whose code this line belongs to, the innermost one.
pub fn around(symbols: &[Symbol], row: u32) -> Option<&Symbol> {
    let is_around =
        |one: &&Symbol| one.kind == Kind::Function && one.is_body && one.rows.contains(&row);
    // What is inside of another one comes after it.
    symbols.iter().rfind(is_around)
}

/// What clangd found in the project. Leaves out what belongs to an SDK.
pub fn of_project(folder: &Path, answer: Option<WorkspaceSymbolResponse>) -> Vec<Symbol> {
    let symbol = |name, around: Option<String>, kind, location: Location| {
        let path = uri_to_path(&location.uri)?;
        let around = around.filter(|around| !around.is_empty());
        path.starts_with(folder).then(|| Symbol {
            name: match around {
                Some(around) => format!("{around}.{name}"),
                None => name,
            },
            detail: String::new(),
            kind: Kind::of(kind),
            path,
            start: location.range.start,
            rows: rows(location.range),
            is_body: true,
        })
    };
    match answer {
        Some(WorkspaceSymbolResponse::Flat(all)) => all
            .into_iter()
            .filter_map(|one| symbol(one.name, one.container_name, one.kind, one.location))
            .collect(),
        Some(WorkspaceSymbolResponse::Nested(all)) => all
            .into_iter()
            .filter_map(|one| match one.location {
                OneOf::Left(place) => symbol(one.name, one.container_name, one.kind, place),
                OneOf::Right(_) => None,
            })
            .collect(),
        None => Vec::new(),
    }
}

/// Both lists, without what stands in both. Those of the open file come first.
pub fn joined(mut first: Vec<Symbol>, second: Vec<Symbol>) -> Vec<Symbol> {
    for symbol in second {
        let is_same = |old: &Symbol| old.path == symbol.path && old.start == symbol.start;
        if !first.iter().any(is_same) {
            first.push(symbol);
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::{Kind, Position, Symbol, around, ends_with_brace, functions};

    fn function(name: &str, is_body: bool) -> Symbol {
        Symbol {
            name: name.into(),
            detail: String::new(),
            kind: Kind::Function,
            path: "motor.c".into(),
            start: Position::new(0, 0),
            rows: 0..=0,
            is_body,
        }
    }

    #[test]
    fn names_show_where_they_belong() {
        let symbol = |name: &str, children: serde_json::Value| {
            let place = serde_json::json!({
                "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 5 },
            });
            serde_json::json!({
                "name": name, "kind": 8, "range": place, "selectionRange": place,
                "children": children,
            })
        };
        let speed = symbol("speed", serde_json::json!([]));
        let all = serde_json::json!([symbol("motor_t", serde_json::json!([speed]))]);
        let answer = serde_json::from_value(all).unwrap();
        let symbols = super::of_file("motor.h".as_ref(), "", Some(answer));
        let names: Vec<_> = symbols.iter().map(|symbol| symbol.name.as_str()).collect();
        assert_eq!(names, ["motor_t", "motor_t.speed"]);
    }

    #[test]
    fn lists_functions_with_code_and_all_of_a_header() {
        let names = |all| -> Vec<_> { functions(all).into_iter().map(|one| one.name).collect() };
        let speed = Symbol {
            kind: Kind::Variable,
            ..function("speed", true)
        };
        let source = vec![function("later", false), function("start", true), speed];
        assert_eq!(names(source), ["start"]);
        let header = vec![function("start", false), function("stop", false)];
        assert_eq!(names(header), ["start", "stop"]);
    }

    #[test]
    fn finds_the_function_around_a_line() {
        let at = |rows, one| Symbol { rows, ..one };
        let all = [
            at(1..=1, function("later", false)),
            at(3..=9, function("start", true)),
            at(5..=6, function("inside", true)),
        ];
        let name = |row| around(&all, row).map(|one| one.name.as_str());
        assert_eq!((name(1), name(2), name(10)), (None, None, None));
        assert_eq!((name(3), name(9)), (Some("start"), Some("start")));
        assert_eq!(name(5), Some("inside"));
    }

    #[test]
    fn a_function_with_code_ends_with_a_brace() {
        let lines = ["int stop(void);", "/* più */ int go(void) {}"];
        assert!(!ends_with_brace(Position::new(0, 14), &lines));
        assert!(ends_with_brace(Position::new(1, 25), &lines));
        assert!(!ends_with_brace(Position::new(7, 0), &lines));
    }
}
