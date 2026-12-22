//! The records of an Intel HEX file: which line holds an address, and which
//! lines are damaged.

use serde::Serialize;

/// One line of the file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Record {
    /// Counted from 1.
    pub line: usize,
    /// The first address of the data. `None` for a record without data.
    pub address: Option<u32>,
    pub length: usize,
    pub meaning: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Record {
    fn contains(&self, address: u64) -> bool {
        self.address.is_some_and(|start| {
            let start = u64::from(start);
            (start..start + self.length as u64).contains(&address)
        })
    }
}

/// Reads all lines, also those after a damaged one.
pub fn records(text: &str) -> Vec<Record> {
    let mut base = 0u32;
    let lines = text.lines().enumerate();
    let lines = lines.filter(|(_, line)| !line.trim().is_empty());
    lines
        .map(|(index, line)| {
            let record = read(line.trim(), &mut base);
            Record {
                line: index + 1,
                ..record
            }
        })
        .collect()
}

/// The record with the data of this address.
pub fn find(text: &str, address: u64) -> Result<Record, String> {
    let records = records(text);
    let found = records.iter().find(|record| record.contains(address));
    if let Some(found) = found {
        return Ok(found.clone());
    }
    let starts = records.iter().filter(|record| record.length > 0);
    let starts = starts.filter_map(|record| record.address);
    let next = starts.filter(|start| u64::from(*start) > address).min();
    let next = next.map(|next| format!(" The next data begins at {next:#010X}."));
    Err(format!(
        "The file has no data at {address:#010X}.{}",
        next.unwrap_or_default()
    ))
}

fn read(line: &str, base: &mut u32) -> Record {
    let damaged = |problem: String| Record {
        line: 0,
        address: None,
        length: 0,
        meaning: "Damaged".into(),
        problem: Some(problem),
    };
    let Some(digits) = line.strip_prefix(':') else {
        return damaged("A record begins with a colon.".into());
    };
    let bytes: Option<Vec<u8>> = (0..digits.len())
        .step_by(2)
        .map(|at| {
            let pair = digits.get(at..at + 2)?;
            let is_hex = pair.bytes().all(|byte| byte.is_ascii_hexdigit());
            is_hex.then(|| u8::from_str_radix(pair, 16).ok())?
        })
        .collect();
    let Some(bytes) = bytes else {
        return damaged("It has something else than pairs of hexadecimal digits.".into());
    };
    let [count, high, low, kind, data @ .., checksum] = bytes.as_slice() else {
        return damaged("The line is too short.".into());
    };
    if data.len() != usize::from(*count) {
        let there = data.len();
        return damaged(format!("It names {count} bytes of data and has {there}."));
    }
    let sum = bytes[..bytes.len() - 1].iter();
    let right = sum.fold(0u8, |sum, byte| sum.wrapping_sub(*byte));
    if right != *checksum {
        return damaged(format!(
            "The checksum is {checksum:02X}. For this content it is {right:02X}."
        ));
    }
    let number = data
        .iter()
        .fold(0u32, |n, byte| (n << 8) | u32::from(*byte));
    let mut address = None;
    let meaning = match (kind, data.len()) {
        (0, length) => {
            address = base.checked_add(u32::from(u16::from_be_bytes([*high, *low])));
            format!("{length} bytes of data")
        }
        (1, 0) => "End of the file".into(),
        (2, 2) => {
            *base = number << 4;
            format!("The next addresses begin at {base:#010X}")
        }
        (4, 2) => {
            *base = number << 16;
            format!("The next addresses begin at {base:#010X}")
        }
        (3 | 5, 4) => format!("The program starts at {number:#010X}"),
        _ => return damaged(format!("A record of the kind {kind:02X} cannot look so.")),
    };
    Record {
        line: 0,
        address,
        length: if *kind == 0 { data.len() } else { 0 },
        meaning,
        problem: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = ":020000040800F2\n:0400100001020304E2\n\n:0100200007D8\n\
                        :04000005080001C12D\n:00000001FF\n";

    #[test]
    fn finds_the_record_of_an_address() {
        let line = |address| find(FILE, address).map(|record| record.line);
        assert_eq!(line(0x0800_0010), Ok(2));
        assert_eq!(line(0x0800_0013), Ok(2));
        assert_eq!(line(0x0800_0020), Ok(4));
        let missing = line(0x0800_0014).unwrap_err();
        assert!(
            missing.contains("next data begins at 0x08000020"),
            "{missing}"
        );
        assert!(!line(0x0900_0000).unwrap_err().contains("next"));
        let meanings: Vec<_> = records(FILE).into_iter().map(|r| r.meaning).collect();
        assert_eq!(meanings[0], "The next addresses begin at 0x08000000");
        assert_eq!(meanings[3], "The program starts at 0x080001C1");
    }

    #[test]
    fn names_each_damaged_record() {
        let text = FILE.replace("04E2", "04E3").replace("0007D8", "0007");
        let records = records(&text);
        let problems = records
            .iter()
            .filter_map(|r| Some((r.line, r.problem.clone()?)));
        let problems: Vec<_> = problems.collect();
        assert_eq!(problems[0].0, 2);
        assert!(problems[0].1.contains("is E3") && problems[0].1.contains("it is E2"));
        assert_eq!(problems[1].0, 4);
        assert!(problems[1].1.contains("names 1 bytes"));
        assert_eq!(problems.len(), 2);
        // The rest can still be found.
        assert_eq!(find(&text, 0x0800_0010).ok(), None);
        assert_eq!(records[4].meaning, "End of the file");
    }
}
