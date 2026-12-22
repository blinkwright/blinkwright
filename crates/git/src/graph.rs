//! Where the lines of a history run.

use crate::Commit;

/// One row of the picture. Columns and colours count from 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// The column of the commit itself.
    pub column: usize,
    pub color: usize,
    /// Lines from the top edge to the middle or through to the lower edge.
    pub lines: Vec<Line>,
    /// The columns that this row needs.
    pub width: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub from: End,
    pub to: End,
    pub color: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Top(usize),
    /// The commit of this row.
    Commit,
    Bottom(usize),
}

/// The commits must be in an order with children before their parents.
pub fn rows(commits: &[Commit]) -> Vec<Row> {
    // The commit that each column waits for, with its colour.
    let mut columns: Vec<Option<(&str, usize)>> = Vec::new();
    let mut colors = 0;
    let mut rows = Vec::with_capacity(commits.len());
    for commit in commits {
        let waits = |slot: &Option<(&str, usize)>| slot.is_some_and(|(id, _)| id == commit.id);
        let known = columns.iter().position(waits);
        let column = known.unwrap_or_else(|| free(&mut columns));
        let color = match columns[column] {
            Some((_, color)) if known.is_some() => color,
            _ => next(&mut colors),
        };
        let before = columns.clone();
        for slot in columns.iter_mut().filter(|slot| waits(slot)) {
            *slot = None;
        }
        let mut lines = Vec::new();
        for (index, parent) in commit.parents.iter().enumerate() {
            let waiting = columns
                .iter()
                .position(|c| c.is_some_and(|(id, _)| id == parent));
            let (target, shade) = match waiting {
                // The first parent keeps the line of this branch straight.
                Some(at) if index > 0 || at < column => (at, columns[at].unwrap().1),
                _ if index == 0 => {
                    columns[column] = Some((parent, color));
                    (column, color)
                }
                _ => {
                    let at = free(&mut columns);
                    columns[at] = Some((parent, next(&mut colors)));
                    (at, columns[at].unwrap().1)
                }
            };
            let shade = if index == 0 { color } else { shade };
            lines.push(Line {
                from: End::Commit,
                to: End::Bottom(target),
                color: shade,
            });
        }
        for (at, slot) in before.iter().enumerate() {
            let Some((id, color)) = *slot else { continue };
            let to = if id == commit.id {
                End::Commit
            } else {
                End::Bottom(at)
            };
            lines.push(Line {
                from: End::Top(at),
                to,
                color,
            });
        }
        while columns.last().is_some_and(Option::is_none) {
            columns.pop();
        }
        let width = before.len().max(columns.len()).max(column + 1);
        rows.push(Row {
            column,
            color,
            lines,
            width,
        });
    }
    rows
}

fn free(columns: &mut Vec<Option<(&str, usize)>>) -> usize {
    columns.iter().position(Option::is_none).unwrap_or_else(|| {
        columns.push(None);
        columns.len() - 1
    })
}

fn next(colors: &mut usize) -> usize {
    *colors += 1;
    *colors - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, parents: &[&str]) -> Commit {
        Commit {
            id: id.into(),
            parents: parents.iter().map(|p| (*p).to_owned()).collect(),
            author: String::new(),
            email: String::new(),
            time: 0,
            refs: Vec::new(),
            head: false,
            subject: String::new(),
        }
    }

    #[test]
    fn a_straight_history_has_one_column() {
        let rows = rows(&[commit("c", &["b"]), commit("b", &["a"]), commit("a", &[])]);
        assert!(
            rows.iter()
                .all(|row| row.column == 0 && row.width == 1 && row.color == 0)
        );
        assert_eq!(rows[0].lines.len(), 1);
        assert_eq!(
            rows[2].lines,
            [Line {
                from: End::Top(0),
                to: End::Commit,
                color: 0
            }]
        );
    }

    #[test]
    fn a_merge_opens_a_column_and_the_common_parent_closes_it() {
        let rows = rows(&[
            commit("m", &["x", "y"]),
            commit("y", &["a"]),
            commit("x", &["a"]),
            commit("a", &[]),
        ]);
        let columns: Vec<_> = rows.iter().map(|row| row.column).collect();
        assert_eq!(columns, [0, 1, 0, 0]);
        assert_eq!(rows[3].width, 2);
        let ends = rows[3].lines.iter().filter(|line| line.to == End::Commit);
        assert_eq!(ends.count(), 2, "both branches start at the common parent");
    }
}
