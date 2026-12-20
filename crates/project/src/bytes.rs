//! Bounded, read-only file pages. File offsets are independent of target addresses.
use serde::Serialize;
use std::{
    fmt::Write as _,
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub const PAGE: u64 = 256;

#[derive(Debug, Serialize)]
pub struct Page {
    pub offset: u64,
    pub size: u64,
    pub data: Vec<u8>,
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

pub fn read(path: &Path, offset: u64) -> Result<Page, String> {
    if !path.is_file() {
        return Err("Choose a regular file.".into());
    }
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if offset != 0 && offset >= size {
        return Err(format!(
            "Offset outside the file ({size} bytes). Choose a lower offset."
        ));
    }
    let mut data = vec![0; (size - offset).min(PAGE) as usize];
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(&mut data))
        .map_err(|e| format!("Cannot read this page ({e}). Reload the file."))?;
    Ok(Page { offset, size, data })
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
}
