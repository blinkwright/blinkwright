//! From lines to addresses and back.

use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Component, Path},
};

use crate::{Location, Program};

/// One entry of the line table, valid up to the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row {
    pub address: u32,
    pub file: usize,
    /// 0 for code that belongs to no line.
    pub line: u32,
    /// A good place to stop, because the line before is complete.
    pub statement: bool,
    /// No code from here to the next row.
    pub end: bool,
}

/// Where a breakpoint really is.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// The wanted line, or the next one with code.
    pub line: u32,
    /// Several, when the compiler has copied the line.
    pub addresses: Vec<u32>,
}

impl Program {
    /// Finds the code of a line. `None` if there is none from there on.
    pub fn resolve_line(&self, file: &Path, line: u32) -> Option<Resolved> {
        let file = self.find_file(file)?;
        let rows = || {
            self.rows
                .iter()
                .filter(|r| r.file == file && r.statement && !r.end && r.line >= line)
        };
        let found = rows().map(|row| row.line).min()?;
        // A line far below belongs to another function.
        if found != line && !self.same_function(file, line, found) {
            return None;
        }
        // One address in each function, or copy of a function, is enough.
        let mut addresses = BTreeMap::new();
        for row in rows().filter(|row| row.line == found) {
            let first = addresses
                .entry(self.copy_at(row.address))
                .or_insert(row.address);
            *first = row.address.min(*first);
        }
        let mut addresses: Vec<_> = addresses.into_values().collect();
        addresses.sort_unstable();
        addresses.dedup();
        // At the first instruction of a function, its variables are not ready.
        let mut line = found;
        for address in &mut addresses {
            if let Some(function) = self.function_range(*address)
                && function.start == *address
            {
                *address = self.after_prologue(&function);
                line = self.location(*address).map_or(line, |l| l.line);
            }
        }
        Some(Resolved { line, addresses })
    }

    /// Allows the empty lines and comments before the code of a function.
    fn same_function(&self, file: usize, wanted: u32, found: u32) -> bool {
        let function = |line: u32| {
            let row = self.rows.iter().find(|r| r.file == file && r.line == line);
            row.and_then(|row| self.copy_at(row.address))
        };
        let before = self
            .rows
            .iter()
            .filter(|r| r.file == file && r.line > 0 && r.line < wanted)
            .map(|r| r.line)
            .max();
        match before {
            Some(before) => function(before) == function(found) || found - wanted <= 3,
            None => found - wanted <= 3,
        }
    }

    /// The function and inlined copy that contain an address.
    fn copy_at(&self, address: u32) -> Option<(u32, Option<usize>)> {
        let function = self.function_at(address)?;
        let inlined = function
            .inlined
            .iter()
            .rposition(|i| i.ranges.iter().any(|r| r.contains(&address)));
        Some((function.range.start, inlined))
    }

    /// How many inlined functions are around an address.
    pub fn inline_depth(&self, address: u32) -> usize {
        let Some(function) = self.function_at(address) else {
            return 0;
        };
        let around = |i: &&crate::Inlined| i.ranges.iter().any(|r| r.contains(&address));
        function.inlined.iter().filter(around).count()
    }

    /// How many of them begin exactly there. Nothing of these ran yet, so for
    /// the user the program is still at the line that calls them.
    pub fn inline_begins(&self, address: u32) -> usize {
        let Some(function) = self.function_at(address) else {
            return 0;
        };
        let around = |i: &&crate::Inlined| i.ranges.iter().any(|r| r.contains(&address));
        let begins = |i: &&crate::Inlined| i.ranges.first().is_some_and(|r| r.start == address);
        let inlined = function.inlined.iter().rev().filter(around);
        inlined.take_while(begins).count()
    }

    /// The line at an address, without the innermost `hidden` inlined functions.
    pub fn outer_location(&self, address: u32, hidden: usize) -> Option<Location> {
        let function = self.function_at(address);
        let around = |i: &&crate::Inlined| i.ranges.iter().any(|r| r.contains(&address));
        let inlined = function.into_iter().flat_map(|f| f.inlined.iter().rev());
        match hidden.checked_sub(1) {
            Some(last) => inlined.filter(around).nth(last)?.call.clone(),
            None => self.location(address),
        }
    }

    /// Where the next line starts, going down through the code from an address
    /// to the end of its function.
    pub fn next_line(&self, address: u32) -> Option<u32> {
        let end = self.function_at(address)?.range.end;
        let line = self.location(address)?.line;
        let start = self.rows.partition_point(|row| row.address <= address);
        self.rows[start..]
            .iter()
            .take_while(|row| row.address < end)
            .find(|row| row.statement && !row.end && row.line > 0 && row.line != line)
            .map(|row| row.address)
    }

    fn row_index(&self, address: u32) -> Option<usize> {
        let index = self.rows.partition_point(|row| row.address <= address);
        let index = index.checked_sub(1)?;
        (!self.rows[index].end).then_some(index)
    }

    pub fn location(&self, address: u32) -> Option<Location> {
        let mut index = self.row_index(address)?;
        // Code without a line belongs to the line before it.
        while self.rows[index].line == 0 {
            index = index.checked_sub(1)?;
            if self.rows[index].end {
                return None;
            }
        }
        let row = self.rows[index];
        Some(Location {
            file: self.files[row.file].clone(),
            line: row.line,
        })
    }

    /// Whether a new statement starts exactly here.
    pub fn starts_statement(&self, address: u32) -> bool {
        let start = self.rows.partition_point(|row| row.address < address);
        self.rows[start..]
            .iter()
            .take_while(|row| row.address == address)
            .any(|row| row.statement && !row.end && row.line > 0)
    }

    /// Where the variables of a function are ready: after the instructions that
    /// save registers.
    pub fn after_prologue(&self, function: &Range<u32>) -> u32 {
        let first = self.rows.partition_point(|r| r.address < function.start);
        let mut rows = self.rows[first..]
            .iter()
            .take_while(|r| r.address < function.end)
            .filter(|r| !r.end);
        let Some(start) = rows.next() else {
            return function.start;
        };
        // The next line, or the second part of a function on one line.
        let next = rows
            .clone()
            .find(|r| r.statement && r.line > 0 && r.line != start.line)
            .or_else(|| rows.find(|r| r.statement && r.address > start.address));
        // A function of a header that the compiler has put into this one would
        // be shown in place of it.
        next.filter(|next| next.file == start.file)
            .map_or(function.start, |next| next.address)
    }

    /// The program can have been built in another folder or computer, so the
    /// end of the path decides when the whole path is unknown.
    fn find_file(&self, path: &Path) -> Option<usize> {
        if let Some(index) = self.files.iter().position(|file| file == path) {
            return Some(index);
        }
        let mut best = None;
        for (index, file) in self.files.iter().enumerate() {
            let same = common_end(file, path);
            match best {
                Some((_, most)) if same <= most => {}
                _ if same > 0 => best = Some((index, same)),
                _ => {}
            }
        }
        best.map(|(index, _)| index)
    }
}

/// How many components are equal, counted from the end.
fn common_end(a: &Path, b: &Path) -> usize {
    let names = |path: &Path| {
        let mut names: Vec<_> = path
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .map(|c| c.as_os_str().to_owned())
            .collect();
        names.reverse();
        names
    };
    names(a)
        .iter()
        .zip(&names(b))
        .take_while(|(a, b)| a == b)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_paths_from_the_end() {
        let count = |a: &str, b: &str| common_end(Path::new(a), Path::new(b));
        assert_eq!(count("/a/src/main.c", "/b/src/main.c"), 2);
        assert_eq!(count("/a/src/main.c", "/a/src/motor.c"), 0);
    }

    #[test]
    fn a_function_does_not_begin_in_a_header() {
        let row = |address, file, line| Row {
            address,
            file,
            line,
            statement: true,
            end: false,
        };
        // `main` begins with a function of the header that was put into it.
        let mut program = Program::empty();
        program.rows = vec![row(0x100, 0, 90), row(0x102, 1, 222), row(0x106, 0, 90)];
        assert_eq!(program.after_prologue(&(0x100..0x120)), 0x100);
        program.rows[1] = row(0x102, 0, 91);
        assert_eq!(program.after_prologue(&(0x100..0x120)), 0x102);
    }
}
