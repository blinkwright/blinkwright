//! What to read, and what to write.

use std::collections::BTreeSet;

use crate::{Error, Field, Register, Result};

/// Longer blocks would stop other work for too long.
const LONGEST: u32 = 256;

/// Words that can be read together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadBlock {
    pub address: u32,
    /// Number of bytes, a multiple of four.
    pub length: u32,
}

/// Plans to read registers in few steps. Whole words are read, because many
/// peripherals refuse anything else. A word is left out if it contains a
/// register that must not be read, unless it is the only one wanted.
pub fn read_blocks(all: &[Register], wanted: &[&Register]) -> Vec<ReadBlock> {
    let word = |register: &Register| register.address & !3;
    let kept: BTreeSet<_> = all
        .iter()
        .filter(|register| register.changes_when_read)
        .map(word)
        .collect();
    let alone = wanted.len() == 1;
    let words: BTreeSet<_> = wanted
        .iter()
        .filter(|register| register.readable)
        .map(|register| word(register))
        .filter(|word| alone || !kept.contains(word))
        .collect();
    let mut blocks: Vec<ReadBlock> = Vec::new();
    for address in words {
        match blocks.last_mut() {
            Some(last)
                if last.address.checked_add(last.length) == Some(address)
                    && last.length < LONGEST =>
            {
                last.length += 4;
            }
            _ => blocks.push(ReadBlock { address, length: 4 }),
        }
    }
    blocks
}

/// A number, or the name of one of the choices of a field.
pub fn parse_value(text: &str, field: Option<&Field>) -> Result<u32> {
    let text = text.trim();
    let choice = field
        .into_iter()
        .flat_map(|field| &field.choices)
        .find(|choice| choice.name.eq_ignore_ascii_case(text));
    if let Some(choice) = choice {
        return Ok(choice.value);
    }
    let lower = text.to_lowercase().replace('_', "");
    let number = if let Some(digits) = lower.strip_prefix("0x") {
        u32::from_str_radix(digits, 16)
    } else if let Some(digits) = lower.strip_prefix("0b") {
        u32::from_str_radix(digits, 2)
    } else {
        lower.parse()
    };
    number.map_err(|_| Error(format!("`{text}` is not a value")))
}

#[cfg(test)]
mod tests {
    use super::{ReadBlock, parse_value, read_blocks};
    use crate::{Choice, Field, Register};

    fn register(address: u32, changes_when_read: bool) -> Register {
        Register {
            address,
            readable: true,
            changes_when_read,
            ..Default::default()
        }
    }

    #[test]
    fn reads_neighbours_together_and_leaves_out_the_rest() {
        let all = [
            register(0x00, false),
            register(0x04, true),
            register(0x08, false),
            register(0x0A, false),
            register(0x0C, false),
            register(0x20, false),
        ];
        let wanted: Vec<_> = all.iter().collect();
        let block = |address, length| ReadBlock { address, length };
        assert_eq!(
            read_blocks(&all, &wanted),
            [block(0x00, 4), block(0x08, 8), block(0x20, 4)]
        );
        // The user asks for exactly this one.
        assert_eq!(read_blocks(&all, &[&all[1]]), [block(0x04, 4)]);
    }

    #[test]
    fn values_can_have_names() {
        let field = Field {
            choices: vec![Choice {
                value: 2,
                name: "Alternate".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(parse_value("alternate", Some(&field)).unwrap(), 2);
        assert_eq!(parse_value("0x1F", None).unwrap(), 31);
        assert_eq!(parse_value("0b1_01", None).unwrap(), 5);
        assert!(parse_value("fast", Some(&field)).is_err());
    }
}
