//! HEX and BIN files of any built program, without a rule in its build files.
//!
//! They hold what `flash` writes, with a bootloader and the other images that
//! belong to the program.
use crate::{Project, System, images, resolve_program, size, system};
use probe::image::{Part, parts};
use serde::Serialize;
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

/// A BIN file has no addresses, so it holds every byte between its parts.
const MOST_BIN: u64 = 64 * 1024 * 1024;
/// Bytes in a line of a HEX file. Every programmer reads this length.
const LINE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Hex,
    Bin,
}

impl Format {
    /// The extension decides.
    pub fn of(path: &Path) -> Result<Self, String> {
        let end = path.extension().unwrap_or_default().to_ascii_lowercase();
        match end.to_str() {
            Some("hex" | "ihex") => Ok(Self::Hex),
            Some("bin") => Ok(Self::Bin),
            _ => Err(format!(
                "Give {} the extension .hex or .bin.",
                path.display()
            )),
        }
    }
}

/// What one file got.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Written {
    pub file: PathBuf,
    pub size: u64,
    /// Where the first byte belongs. A BIN file does not say it itself.
    pub address: u32,
}

/// The bytes of a program and where they belong, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// The files that it was made of.
    pub sources: Vec<PathBuf>,
    parts: Vec<Part>,
}

impl Image {
    /// The program of the project with everything that belongs to it.
    pub fn for_project(folder: &Path) -> Result<Self, String> {
        if system(folder) == System::EspIdf {
            return Err("ESP-IDF already writes the BIN files that an ESP32 needs into the build folder. For a single file run `idf.py merge-bin`.".into());
        }
        let project = Project::load(folder).map_err(|e| storage::explain(&e))?;
        let program = resolve_program(folder, &project)?
            .ok_or("No built program found. Build the project first.")?;
        Self::read(&images(folder, &project, &program))
    }

    /// Of bytes that come from no file.
    pub fn of(address: u32, data: Vec<u8>) -> Self {
        Self {
            sources: Vec::new(),
            parts: vec![Part { address, data }],
        }
    }

    pub fn read(files: &[PathBuf]) -> Result<Self, String> {
        let mut all = Vec::new();
        for file in files {
            if !file.is_file() {
                return Err(format!(
                    "Cannot find {}. Build the project, and check `extra` in blinkwright.toml.",
                    file.display()
                ));
            }
            all.extend(content(file)?);
        }
        Ok(Self {
            sources: files.to_vec(),
            parts: joined(all)?,
        })
    }

    /// The bytes with their addresses in flash, in order.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    pub fn address(&self) -> u32 {
        self.parts[0].address
    }

    /// The address after the last byte.
    pub fn end(&self) -> u64 {
        self.parts.last().map_or(0, end)
    }

    /// Bytes that belong to the program.
    pub fn len(&self) -> u64 {
        self.parts.iter().map(|part| part.data.len() as u64).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Bytes of a BIN file that only fill the space between the parts.
    pub fn gaps(&self) -> u64 {
        self.end() - u64::from(self.address()) - self.len()
    }

    pub fn content(&self, format: Format, fill: u8) -> Result<Vec<u8>, String> {
        match format {
            Format::Hex => Ok(self.hex().into_bytes()),
            Format::Bin => self.bin(fill),
        }
    }

    /// Writes all files or none, if the program does not fit into one of them.
    /// Existing files are replaced.
    pub fn write(&self, files: &[PathBuf], fill: u8) -> Result<Vec<Written>, String> {
        let mut ready = Vec::new();
        for file in files {
            if self.sources.iter().any(|source| same(source, file)) {
                return Err(format!(
                    "{} is part of the program. Choose another name.",
                    file.display()
                ));
            }
            ready.push((file, self.content(Format::of(file)?, fill)?));
        }
        let mut written = Vec::new();
        for (file, content) in ready {
            let folder = file.parent().filter(|f| !f.as_os_str().is_empty());
            folder
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| {
                    let folder = folder.unwrap_or(Path::new("."));
                    storage::replace(&folder.join(file.file_name().unwrap_or_default()), &content)
                })
                .map_err(|e| {
                    format!("Cannot write {}. {}", file.display(), storage::explain(&e))
                })?;
            written.push(Written {
                file: file.clone(),
                size: content.len() as u64,
                address: self.address(),
            });
        }
        Ok(written)
    }

    fn hex(&self) -> String {
        let mut text = String::new();
        let mut high = 0;
        for part in &self.parts {
            let mut address = part.address;
            let mut data = part.data.as_slice();
            while !data.is_empty() {
                if address >> 16 != high {
                    high = address >> 16;
                    record(&mut text, 0, 4, &(high as u16).to_be_bytes());
                }
                // A line must not cross the 64 KiB that its address can count.
                let room = 0x1_0000 - (address as usize & 0xffff);
                let (line, rest) = data.split_at(data.len().min(LINE).min(room));
                record(&mut text, address as u16, 0, line);
                address = address.wrapping_add(line.len() as u32);
                data = rest;
            }
        }
        record(&mut text, 0, 1, &[]);
        text
    }

    fn bin(&self, fill: u8) -> Result<Vec<u8>, String> {
        let start = u64::from(self.address());
        if self.end() - start > MOST_BIN {
            return Err(format!(
                "The program has parts from {start:#010X} to {:#010X}, and a BIN file would hold everything between them. Choose HEX, which stores addresses.",
                self.end()
            ));
        }
        let mut bytes = vec![fill; (self.end() - start) as usize];
        for part in &self.parts {
            let at = (u64::from(part.address) - start) as usize;
            bytes[at..at + part.data.len()].copy_from_slice(&part.data);
        }
        Ok(bytes)
    }
}

/// Where exports go if nobody says it: a folder that no build cleans, named
/// after the project.
pub fn suggested(folder: &Path) -> PathBuf {
    let name = Project::load(folder).map(|p| p.project.name);
    let name = name.ok().filter(|name| crate::validate_name(name).is_ok());
    let own = || folder.file_name().map(|n| n.to_string_lossy().into_owned());
    let name = name.or_else(own).unwrap_or_else(|| "firmware".into());
    folder.join("export").join(format!("{name}.hex"))
}

fn content(file: &Path) -> Result<Vec<Part>, String> {
    if file
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("hex"))
    {
        return parts(file).map_err(|e| e.to_string());
    }
    let part = |(address, data)| {
        let address = u32::try_from(address)
            .map_err(|_| "The program goes beyond the addresses of a 32-bit chip.")?;
        Ok(Part { address, data })
    };
    size::contents(file)?.into_iter().map(part).collect()
}

fn end(part: &Part) -> u64 {
    u64::from(part.address) + part.data.len() as u64
}

fn same(one: &Path, other: &Path) -> bool {
    matches!((dunce::canonicalize(one), dunce::canonicalize(other)), (Ok(a), Ok(b)) if a == b)
}

/// In the order of the addresses, with neighbours put together.
fn joined(mut parts: Vec<Part>) -> Result<Vec<Part>, String> {
    parts.retain(|part| !part.data.is_empty());
    parts.sort_by_key(|part| part.address);
    let mut all: Vec<Part> = Vec::new();
    for part in parts {
        if end(&part) > 1 << 32 {
            return Err("The program goes beyond the addresses of a 32-bit chip.".into());
        }
        match all.last_mut() {
            Some(last) if end(last) > u64::from(part.address) => {
                return Err(format!(
                    "Two parts of the program use address {:#010X}. Check the bootloader and `extra` in blinkwright.toml.",
                    part.address
                ));
            }
            Some(last) if end(last) == u64::from(part.address) => last.data.extend(part.data),
            _ => all.push(part),
        }
    }
    if all.is_empty() {
        return Err("The program has nothing to write to a chip.".into());
    }
    Ok(all)
}

fn record(text: &mut String, address: u16, kind: u8, data: &[u8]) {
    let [high, low] = address.to_be_bytes();
    let head = [data.len() as u8, high, low, kind];
    let mut sum = 0u8;
    text.push(':');
    for byte in head.iter().chain(data) {
        sum = sum.wrapping_add(*byte);
        write!(text, "{byte:02X}").expect("text grows");
    }
    writeln!(text, "{:02X}\r", sum.wrapping_neg()).expect("text grows");
}

#[cfg(test)]
mod tests {
    use super::*;
    use probe::image::from_hex;

    fn image(parts: &[(u32, usize)]) -> Result<Image, String> {
        let parts = parts.iter().map(|&(address, length)| Part {
            address,
            data: (0..length).map(|n| n as u8).collect(),
        });
        Ok(Image {
            sources: Vec::new(),
            parts: joined(parts.collect())?,
        })
    }

    #[test]
    fn hex_files_keep_every_byte_and_address() {
        // Not aligned, across 64 KiB, with a gap, and out of order.
        let image = image(&[(0x0803_0000, 5), (0x0800_fff3, 40), (0x0800_0000, 16)]).unwrap();
        let text = image.hex();
        assert_eq!(from_hex(&text).unwrap(), image.parts);
        assert!(text.lines().all(|line| line.len() <= 43));
        assert!(text.ends_with(":00000001FF\r\n"));
        // Data at address 0 needs no line for the upper half.
        assert!(
            super::tests::image(&[(0, 1)])
                .unwrap()
                .hex()
                .starts_with(":0100000000FF")
        );
    }

    #[test]
    fn bin_files_fill_gaps_and_refuse_distant_parts() {
        let near = image(&[(0x100, 2), (0x104, 1)]).unwrap();
        assert_eq!(near.bin(0xff).unwrap(), [0, 1, 0xff, 0xff, 0]);
        assert_eq!((near.len(), near.gaps()), (3, 2));
        // The settings of an nRF52 are far from its flash.
        let far = image(&[(0, 4), (0x1000_1000, 4)]).unwrap();
        assert!(far.bin(0).unwrap_err().contains("Choose HEX"));
        assert_eq!(from_hex(&far.hex()).unwrap(), far.parts);
    }

    #[test]
    fn refuses_parts_that_cannot_both_be_right() {
        assert!(image(&[(0x100, 8), (0x104, 8)]).is_err());
        assert!(image(&[(0xffff_fffc, 8)]).is_err());
        assert!(image(&[(0xffff_fffc, 4)]).unwrap().hex().len() > 20);
        assert!(image(&[(0x100, 0)]).is_err());
        assert_eq!(image(&[(0x108, 8), (0x100, 8)]).unwrap().parts.len(), 1);
    }

    #[test]
    fn writes_all_files_or_none() {
        let folder = crate::tests::folder("export");
        let far = image(&[(0, 4), (0x1000_1000, 4)]).unwrap();
        let files = ["new/a.hex", "new/a.bin"].map(|name| folder.join(name));
        assert!(far.write(&files, 0).is_err());
        assert!(!folder.join("new").exists());
        let near = image(&[(0x100, 4)]).unwrap();
        let written = near.write(&files, 0).unwrap();
        assert_eq!((written[1].size, written[1].address), (4, 0x100));
        assert_eq!(fs::read(&files[1]).unwrap(), [0, 1, 2, 3]);
        assert!(near.write(&[folder.join("a.elf")], 0).is_err());
        let from_hex = Image::read(&files[..1]).unwrap();
        assert!(from_hex.write(&files[..1], 0).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn sends_esp_projects_to_their_own_tool() {
        let folder = crate::tests::folder("export-esp");
        let path = crate::create_project(&folder, "radio", "esp32c6").unwrap();
        assert!(Image::for_project(&path).unwrap_err().contains("merge-bin"));
        assert_eq!(suggested(&path), path.join("export/radio.hex"));
        fs::remove_dir_all(folder).unwrap();
    }
}
