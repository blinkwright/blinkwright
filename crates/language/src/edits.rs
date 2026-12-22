//! Changes of text, as the server describes them.

use std::{collections::BTreeMap, path::PathBuf};

use lsp_types::{
    DocumentChangeOperation, DocumentChanges, OneOf, Position, TextEdit, WorkspaceEdit,
};

use crate::uri_to_path;

/// The edits of each file. `None` if there is something else in it, such as a
/// new file.
pub fn edits_by_file(edit: WorkspaceEdit) -> Option<BTreeMap<PathBuf, Vec<TextEdit>>> {
    let mut files: BTreeMap<PathBuf, Vec<TextEdit>> = BTreeMap::new();
    for (uri, edits) in edit.changes.unwrap_or_default() {
        files.entry(uri_to_path(&uri)?).or_default().extend(edits);
    }
    let documents = match edit.document_changes {
        None => Vec::new(),
        Some(DocumentChanges::Edits(edits)) => edits,
        Some(DocumentChanges::Operations(operations)) => operations
            .into_iter()
            .map(|operation| match operation {
                DocumentChangeOperation::Edit(edit) => Some(edit),
                DocumentChangeOperation::Op(_) => None,
            })
            .collect::<Option<_>>()?,
    };
    for document in documents {
        let edits = document.edits.into_iter().map(|edit| match edit {
            OneOf::Left(edit) => edit,
            OneOf::Right(edit) => edit.text_edit,
        });
        let file = uri_to_path(&document.text_document.uri)?;
        files.entry(file).or_default().extend(edits);
    }
    Some(files)
}

/// Where a position is in the text, in bytes. Columns count characters.
fn offset(text: &str, position: Position) -> Option<usize> {
    let mut start = 0;
    let mut lines = text.split_inclusive('\n');
    for _ in 0..position.line {
        start += lines.next()?.len();
    }
    let line = lines.next().unwrap_or_default();
    let mut places = line.char_indices().map(|(at, _)| at).chain([line.len()]);
    Some(start + places.nth(position.character as usize)?)
}

/// Replaces `old` at all these places. `None` if one of them has another text,
/// because then the server knows an older version of the file.
pub fn replace(text: &str, old: &str, edits: &[TextEdit]) -> Option<String> {
    replace_each(text, edits.iter().map(|edit| (old, edit)))
}

/// Like [`replace`], with the text that each place should have.
pub fn replace_each<'a>(
    text: &str,
    edits: impl IntoIterator<Item = (&'a str, &'a TextEdit)>,
) -> Option<String> {
    let mut places = Vec::new();
    for (old, edit) in edits {
        let range = offset(text, edit.range.start)?..offset(text, edit.range.end)?;
        if text.get(range.clone())? != old {
            return None;
        }
        places.push((range, edit.new_text.as_str()));
    }
    places.sort_by_key(|(range, _)| range.start);
    places.dedup();
    let mut result = String::with_capacity(text.len());
    let mut end = 0;
    for (range, new) in places {
        result.push_str(text.get(end..range.start)?);
        result.push_str(new);
        end = range.end;
    }
    result.push_str(&text[end..]);
    Some(result)
}

#[cfg(test)]
mod tests {
    use lsp_types::Range;

    use super::*;

    #[test]
    fn replaces_only_what_it_expects() {
        let edit = |line, start, end| {
            let range = Range::new(Position::new(line, start), Position::new(line, end));
            TextEdit::new(range, "rpm".into())
        };
        let text = "/* però */ int speed;\r\nspeed = speed + 1;";
        let edits = [edit(1, 8, 13), edit(0, 15, 20), edit(1, 0, 5)];
        let new = replace(text, "speed", &edits).unwrap();
        assert_eq!(new, "/* però */ int rpm;\r\nrpm = rpm + 1;");
        assert_eq!(replace(text, "speed", &[edit(0, 14, 19)]), None);
        assert_eq!(replace(text, "speed", &[edit(7, 0, 5)]), None);
    }
}
