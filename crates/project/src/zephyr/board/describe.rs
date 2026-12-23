//! `board.yml`, which names a board and its chips. Only how far a line is
//! indented matters here, so the parts that stay are taken over as they are.

use std::fmt::Write as _;

/// One board of the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub name: String,
    socs: Vec<(String, Vec<String>)>,
    revision: Vec<String>,
}

fn depth(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn plain(value: &str) -> String {
    let value = value.split(" #").next().unwrap_or_default();
    value.trim().trim_matches(['"', '\'']).to_owned()
}

/// The entries of a list, each without the depth of the list.
fn items(lines: &[String]) -> Vec<Vec<String>> {
    let mut items: Vec<Vec<String>> = Vec::new();
    let Some(outer) = lines.first().map(|line| depth(line)) else {
        return items;
    };
    for line in lines {
        let inner = line.get(outer..).unwrap_or_default();
        match inner.strip_prefix('-') {
            Some(rest) => items.push(vec![format!(" {rest}")]),
            None => items
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|item| item.push(inner.to_owned())),
        }
    }
    items
}

/// The names with their values: what follows in the line, and what lies below.
fn keys(lines: &[String]) -> Vec<(String, String, Vec<String>)> {
    let mut keys: Vec<(String, String, Vec<String>)> = Vec::new();
    let Some(outer) = lines.first().map(|line| depth(line)) else {
        return keys;
    };
    for line in lines {
        let is_item = line.trim_start().starts_with('-');
        match line.trim().split_once(':') {
            Some((name, value)) if depth(line) == outer && !is_item => {
                keys.push((plain(name), plain(value), Vec::new()));
            }
            _ => {
                if let Some((.., below)) = keys.last_mut() {
                    below.push(line.clone());
                }
            }
        }
    }
    keys
}

fn board(lines: &[String]) -> Board {
    let mut board = Board::default();
    for (key, value, below) in keys(lines) {
        match key.as_str() {
            "name" => board.name = value,
            "socs" => {
                board.socs = items(&below)
                    .into_iter()
                    .filter_map(|item| {
                        let keys = keys(&item);
                        let (_, name, _) = keys.into_iter().find(|(key, ..)| key == "name")?;
                        Some((name, item))
                    })
                    .collect();
            }
            "revision" => board.revision = below,
            _ => {}
        }
    }
    board
}

pub fn read(text: &str) -> Vec<Board> {
    let lines = text.lines().map(|line| line.trim_end().to_owned());
    let lines: Vec<_> = lines
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .collect();
    let mut boards = Vec::new();
    for (key, _, below) in keys(&lines) {
        match key.as_str() {
            "board" => boards.push(board(&below)),
            "boards" => boards.extend(items(&below).iter().map(|item| board(item))),
            _ => {}
        }
    }
    boards.retain(|board| !board.name.is_empty());
    boards
}

impl Board {
    pub fn socs(&self) -> impl Iterator<Item = &str> {
        self.socs.iter().map(|(name, _)| name.as_str())
    }

    /// The file for a board that has only the one chip, or all if none is named.
    pub fn renamed(&self, name: &str, title: &str, soc: &str) -> String {
        let mut text = format!("board:\n  name: {name}\n  full_name: \"{title}\"\n  socs:\n");
        let is_kept = |own: &str| soc.is_empty() || own == soc;
        for (_, item) in self.socs.iter().filter(|(own, _)| is_kept(own)) {
            let inner = item.first().map_or(0, |line| depth(line));
            for (index, line) in item.iter().enumerate() {
                let start = if index == 0 { "    - " } else { "      " };
                let _ = writeln!(text, "{start}{}", line.get(inner..).unwrap_or_default());
            }
        }
        if let Some(outer) = self.revision.first().map(|line| depth(line)) {
            text += "  revision:\n";
            for line in &self.revision {
                let _ = writeln!(text, "    {}", line.get(outer..).unwrap_or_default());
            }
        }
        text
    }
}
