//! Bounded, read-only file pages. File offsets are independent of target addresses.
use serde::Serialize;
use std::{
    fmt::Write as _,
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub const PAGE: u64 = 256;
/// Bound the work of one search, with a resumable offset for larger files.
pub const SEARCH_WINDOW: u64 = 16 * 1024 * 1024;
const MAX_PATTERN: usize = 4096;

#[derive(Debug, Serialize)]
pub struct Page {
    pub offset: u64,
    pub size: u64,
    pub data: Vec<u8>,
}

#[derive(Debug, Serialize)]
pub struct Search {
    pub size: u64,
    pub found: Option<u64>,
    pub next_offset: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Difference {
    pub offset: u64,
    pub before: Option<u8>,
    pub after: Option<u8>,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub before: Page,
    pub after: Page,
    pub differences: Vec<Difference>,
}

pub fn binary(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "bin" | "elf" | "axf" | "o" | "obj" | "a" | "uf2" | "img"
            )
        })
}

pub fn offset(text: &str) -> Result<u64, String> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse(),
    }
    .map_err(|_| "Enter a byte offset such as 256 or 0x100.".into())
}

fn open(path: &Path) -> Result<(fs::File, u64), String> {
    if !path.is_file() {
        return Err("Choose a regular file.".into());
    }
    let file = fs::File::open(path).map_err(|e| storage::explain(&e))?;
    let size = file.metadata().map_err(|e| storage::explain(&e))?.len();
    Ok((file, size))
}

pub fn read(path: &Path, offset: u64) -> Result<Page, String> {
    let (file, size) = open(path)?;
    if offset != 0 && offset >= size {
        return Err(format!(
            "Offset outside the file ({size} bytes). Choose a lower offset."
        ));
    }
    page(file, size, offset)
}

fn page(mut file: fs::File, size: u64, offset: u64) -> Result<Page, String> {
    let mut data = vec![0; size.saturating_sub(offset).min(PAGE) as usize];
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(&mut data))
        .map_err(|e| {
            format!(
                "Cannot read this page. {} Reload the file.",
                storage::explain(&e)
            )
        })?;
    Ok(Page { offset, size, data })
}

/// Exact bytes written in hexadecimal. Whitespace between pairs is optional.
pub fn pattern(text: &str) -> Result<Vec<u8>, String> {
    let error = || "Enter 1 to 4096 hexadecimal bytes, such as DE AD BE EF.".to_owned();
    let digits: Vec<_> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .take(MAX_PATTERN * 2 + 1)
        .collect();
    if digits.is_empty()
        || digits.len() > MAX_PATTERN * 2
        || !digits.len().is_multiple_of(2)
        || !digits.iter().all(u8::is_ascii_hexdigit)
    {
        return Err(error());
    }
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let pair = std::str::from_utf8(pair).map_err(|_| error())?;
            u8::from_str_radix(pair, 16).map_err(|_| error())
        })
        .collect()
}

fn prefixes(pattern: &[u8]) -> Vec<usize> {
    let mut prefix = vec![0; pattern.len()];
    let mut matched = 0;
    for i in 1..pattern.len() {
        while matched > 0 && pattern[i] != pattern[matched] {
            matched = prefix[matched - 1];
        }
        if pattern[i] == pattern[matched] {
            matched += 1;
        }
        prefix[i] = matched;
    }
    prefix
}

pub fn search(path: &Path, start: u64, pattern: &[u8]) -> Result<Search, String> {
    if pattern.is_empty() || pattern.len() > MAX_PATTERN {
        return Err("Choose a pattern of 1 to 4096 bytes.".into());
    }
    let (mut file, size) = open(path)?;
    if start > size {
        return Err("Choose a search offset within the file.".into());
    }
    let end = start.saturating_add(SEARCH_WINDOW).min(size);
    // Include enough lookahead to match a pattern starting at the window boundary.
    let read_end = end.saturating_add(pattern.len() as u64 - 1).min(size);
    file.seek(SeekFrom::Start(start))
        .map_err(|e| storage::explain(&e))?;
    let prefix = prefixes(pattern);
    let mut buffer = [0; 16 * 1024];
    let mut position = start;
    let mut matched = 0;
    while position < read_end {
        let length = (read_end - position).min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..length])
            .map_err(|e| format!("Cannot search ({e}). Reload the file."))?;
        for &byte in &buffer[..length] {
            while matched > 0 && byte != pattern[matched] {
                matched = prefix[matched - 1];
            }
            if byte == pattern[matched] {
                matched += 1;
            }
            position += 1;
            if matched == pattern.len() {
                let found = position - pattern.len() as u64;
                return Ok(Search {
                    size,
                    found: Some(found),
                    next_offset: (found < size - 1).then_some(found + 1),
                });
            }
        }
    }
    Ok(Search {
        size,
        found: None,
        next_offset: (end < size).then_some(end),
    })
}

pub fn compare(before: &Path, after: &Path, offset: u64) -> Result<Comparison, String> {
    let (left, left_size) = open(before)?;
    let (right, right_size) = open(after)?;
    if offset != 0 && offset >= left_size.max(right_size) {
        return Err("Choose an offset within either file.".into());
    }
    let before = page(left, left_size, offset)?;
    let after = page(right, right_size, offset)?;
    let differences = (0..before.data.len().max(after.data.len()))
        .filter_map(|index| {
            let left = before.data.get(index).copied();
            let right = after.data.get(index).copied();
            (left != right).then_some(Difference {
                offset: offset + index as u64,
                before: left,
                after: right,
            })
        })
        .collect();
    Ok(Comparison {
        before,
        after,
        differences,
    })
}

impl Difference {
    pub fn line(&self) -> String {
        let byte =
            |value: Option<u8>| value.map_or_else(|| "--".into(), |value| format!("{value:02X}"));
        format!(
            "{:08X}  {}     {}",
            self.offset,
            byte(self.before),
            byte(self.after)
        )
    }
}

impl Page {
    pub fn lines(&self) -> Vec<String> {
        self.data
            .chunks(16)
            .enumerate()
            .map(|(i, row)| {
                let mut line = format!("{:08X}  ", self.offset + i as u64 * 16);
                for b in row {
                    write!(line, "{b:02X} ").unwrap();
                }
                line.push_str(&" ".repeat(1 + 3 * (16 - row.len())));
                line.extend(row.iter().map(|&b| {
                    if (32..127).contains(&b) {
                        char::from(b)
                    } else {
                        '.'
                    }
                }));
                line
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn reads_only_the_selected_page_and_keeps_partial_rows() {
        let folder = crate::tests::folder("byte-page");
        let path = folder.join("image.BIN");
        assert!(binary(&path));
        fs::write(&path, []).unwrap();
        assert!(read(&path, 0).unwrap().data.is_empty());
        let mut bytes = vec![255; 256];
        bytes.extend([0, b'A', 127, 32]);
        fs::write(&path, &bytes).unwrap();
        assert_eq!(read(&path, 0).unwrap().data.len(), 256);
        let last = read(&path, offset("0x100").unwrap()).unwrap();
        let lines = last.lines();
        assert!(lines[0].starts_with("00000100  00 41 7F 20 "));
        assert!(lines[0].ends_with(".A. "));
        assert!(read(&path, 260).is_err());
        assert!(offset("-1").is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_patterns_across_read_and_resume_boundaries() {
        let folder = crate::tests::folder("byte-search");
        let path = folder.join("image.bin");
        let mut file = fs::File::create(&path).unwrap();
        file.set_len(SEARCH_WINDOW + 128).unwrap();
        file.seek(SeekFrom::Start(16 * 1024 - 2)).unwrap();
        file.write_all(b"abababa").unwrap();
        file.seek(SeekFrom::Start(SEARCH_WINDOW - 2)).unwrap();
        file.write_all(b"ABCD").unwrap();
        file.seek(SeekFrom::Start(SEARCH_WINDOW + 12)).unwrap();
        file.write_all(b"EFGH").unwrap();
        drop(file);
        assert_eq!(pattern("61 62 61 62 61").unwrap(), b"ababa");
        assert!(pattern("+1").is_err());
        assert!(pattern("F").is_err());
        let found = search(&path, 0, b"ababa").unwrap();
        assert_eq!(found.found, Some(16 * 1024 - 2));
        let overlap = search(&path, found.next_offset.unwrap(), b"ababa").unwrap();
        assert_eq!(overlap.found, Some(16 * 1024));
        assert_eq!(
            search(&path, 0, b"ABCD").unwrap().found,
            Some(SEARCH_WINDOW - 2)
        );
        let first = search(&path, 0, b"EFGH").unwrap();
        assert_eq!(first.found, None);
        assert_eq!(first.next_offset, Some(SEARCH_WINDOW));
        assert_eq!(
            search(&path, first.next_offset.unwrap(), b"EFGH")
                .unwrap()
                .found,
            Some(SEARCH_WINDOW + 12)
        );
        assert!(
            search(&path, SEARCH_WINDOW + 128, b"EFGH")
                .unwrap()
                .next_offset
                .is_none()
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn compares_pages_and_bytes_missing_from_a_shorter_file() {
        let folder = crate::tests::folder("byte-compare");
        let before = folder.join("before.bin");
        let after = folder.join("after.bin");
        fs::write(&before, [0, 1, 2]).unwrap();
        fs::write(&after, [0, 9, 2, 3]).unwrap();
        let compared = compare(&before, &after, 0).unwrap();
        assert_eq!(compared.differences.len(), 2);
        assert_eq!(compared.differences[0].before, Some(1));
        assert_eq!(compared.differences[0].after, Some(9));
        assert_eq!(compared.differences[1].before, None);
        assert_eq!(compared.differences[1].after, Some(3));
        assert_eq!(
            compare(&before, &after, 3).unwrap().differences[0].offset,
            3
        );
        assert!(compare(&before, &after, 4).is_err());
        assert_eq!(fs::read(before).unwrap(), [0, 1, 2]);
        assert_eq!(fs::read(after).unwrap(), [0, 9, 2, 3]);
        fs::remove_dir_all(folder).unwrap();
    }
}
