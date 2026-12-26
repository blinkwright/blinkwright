//! The option bytes of an STM32, as the files of STM32CubeProgrammer describe
//! them.
//!
//! This only reads. Some files also tell which registers to write before a
//! condition can be read. That is never done: what depends on such a
//! condition is left out.

use std::collections::HashMap;

use roxmltree::{Document, Node};

use crate::{Error, Result};

/// What the chip has now, and what it means.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    pub chip: String,
    pub groups: Vec<Group>,
    /// Some could not be read, or it is not known which of them this chip has.
    pub incomplete: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub options: Vec<OptionByte>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OptionByte {
    pub name: String,
    pub description: String,
    pub address: u32,
    /// Lowest bit in the word at `address`.
    pub bit: u32,
    pub width: u32,
    pub value: u32,
    pub meaning: Option<String>,
    /// The values that the file names, except for those that count per bit.
    pub choices: Vec<(u32, String)>,
    /// Whether what is written has the same form as what is read.
    pub writable: bool,
}

/// Reads each word once.
struct Words<'a> {
    read: &'a mut dyn FnMut(u32) -> Option<u32>,
    known: HashMap<u32, Option<u32>>,
}

impl Words<'_> {
    fn get(&mut self, address: u32) -> Option<u32> {
        *self
            .known
            .entry(address)
            .or_insert_with(|| (self.read)(address))
    }

    /// Some conditions name an address inside of a word.
    fn anywhere(&mut self, address: u32) -> Option<u32> {
        let shift = address % 4 * 8;
        let low = self.get(address / 4 * 4)? >> shift;
        if shift == 0 {
            return Some(low);
        }
        // The mask may not need the next word, which can be missing.
        let next = self.get((address / 4 + 1) * 4).unwrap_or(0);
        Some(low | next << (32 - shift))
    }
}

/// `read` gets a word of the chip, or nothing if that failed.
pub fn read_options(content: &str, read: &mut dyn FnMut(u32) -> Option<u32>) -> Result<Options> {
    let document = Document::parse(content).map_err(|error| Error(error.to_string()))?;
    let root = document.root_element();
    let mut words = Words {
        read,
        known: HashMap::new(),
    };
    let kind = configuration(root, &mut words);
    let mut found = Options {
        chip: root
            .descendants()
            .find(|node| node.has_tag_name("Device"))
            .and_then(|device| text(device, "Name"))
            .unwrap_or_default(),
        ..Options::default()
    };
    let places = root.descendants().filter(|node| {
        node.has_tag_name("Peripheral") && text(*node, "Name").as_deref() == Some("Option Bytes")
    });
    let mut banks = Vec::new();
    for place in places {
        banks.extend(elements(place, "Bank"));
        // Newer families have a list of banks for each variant, because with
        // TrustZone the same registers are at another address.
        for variant in elements(place, "Configuration") {
            match applies(variant, kind.as_deref()) {
                Some(true) => banks.extend(elements(variant, "Bank")),
                Some(false) => {}
                None => found.incomplete = true,
            }
        }
    }
    banks.retain(|bank| bank.attribute("interface") != Some("Bootloader"));
    for category in banks.iter().flat_map(|bank| elements(*bank, "Category")) {
        let name = text(category, "Name").unwrap_or_default();
        for field in elements(category, "Field") {
            for bits in field.descendants().filter(|n| n.has_tag_name("Bit")) {
                match applies(bits, kind.as_deref()) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => {
                        found.incomplete = true;
                        continue;
                    }
                }
                // Another register shows what these have now.
                if text(bits, "Access").as_deref() == Some("W") {
                    continue;
                }
                match option(field, bits, &mut words) {
                    Some(option) => add(&mut found.groups, &name, option),
                    None => found.incomplete = true,
                }
            }
        }
    }
    Ok(found)
}

fn add(groups: &mut Vec<Group>, name: &str, option: OptionByte) {
    let index = groups.iter().position(|group| group.name == name);
    let index = index.unwrap_or_else(|| {
        groups.push(Group {
            name: name.to_owned(),
            options: Vec::new(),
        });
        groups.len() - 1
    });
    groups[index].options.push(option);
}

/// The number of the variant of this chip, if it can be told by reading alone.
fn configuration(root: Node, words: &mut Words) -> Option<String> {
    let interface = root.descendants().find(|node| {
        node.has_tag_name("Interface") && node.attribute("name") != Some("Bootloader")
    })?;
    for configuration in elements(interface, "Configuration") {
        let conditions = configuration.descendants().filter(Node::is_element);
        let mut fits = true;
        for condition in conditions {
            match condition.tag_name().name() {
                "WriteRegister" => return None,
                "ReadRegister" => {
                    let [address, mask, value] =
                        ["address", "mask", "value"].map(|name| number(condition.attribute(name)?));
                    // Stands for something that no register tells.
                    if mask? == 0 {
                        return None;
                    }
                    fits &= words.anywhere(address?)? & mask? == value?;
                }
                _ => {}
            }
        }
        if fits {
            return number(configuration.attribute("number")?).map(|n| n.to_string());
        }
    }
    None
}

/// Whether the variant has these bits, or this list of banks. Nothing if the variant is not known.
fn applies(part: Node, kind: Option<&str>) -> Option<bool> {
    let Some(list) = part.attribute("config") else {
        return Some(true);
    };
    let kind = kind?;
    Some(list.split(',').any(|one| one.trim() == kind))
}

fn option(field: Node, bits: Node, words: &mut Words) -> Option<OptionByte> {
    let place = elements(field, "Parameters").next()?;
    let mut address = number(place.attribute("address")?)?;
    let mut bit = number(&text(bits, "BitOffset")?)?;
    let width = number(&text(bits, "BitWidth")?)?;
    address = address.checked_add(bit / 32 * 4)?;
    bit %= 32;
    if address % 4 != 0 || width == 0 || bit + width > 32 {
        return None;
    }
    let value = (words.get(address)? >> bit) & (u32::MAX >> (32 - width));
    let name = text(bits, "Name")?;
    // ST's program takes the name without the remark that some files have there.
    let name = name.split(" (").next().unwrap_or_default().to_owned();
    let values = elements(bits, "Values").next();
    let per_bit = values.is_some_and(|v| v.attribute("ByBit") == Some("true"));
    let named = values.filter(|_| !per_bit).into_iter();
    let choices = named
        .flat_map(|values| elements(values, "Val"))
        .filter_map(|node| {
            let value = node.attribute("value").and_then(number)?;
            Some((value, value_text(node)?))
        });
    let writable = text(bits, "Access").as_deref() == Some("RW") || has_twin(bits, &name, width);
    Some(OptionByte {
        writable,
        choices: choices.collect(),
        meaning: values.and_then(|values| meaning(&name, values, value, width)),
        description: text(bits, "Description").unwrap_or_default(),
        name,
        address,
        bit,
        width,
        value,
    })
}

/// Whether another register takes the new value of these bits. In the STM32F1
/// it can have fewer of them.
fn has_twin(bits: Node, name: &str, width: u32) -> bool {
    let root = bits.document().root_element();
    let all = root.descendants().filter(|node| node.has_tag_name("Bit"));
    let mut twins = all
        .filter(|node| text(*node, "Access").as_deref() == Some("W"))
        .filter(|node| text(*node, "Name").as_deref() == Some(name))
        .peekable();
    let same = |node: Node| text(node, "BitWidth").as_deref().and_then(number) == Some(width);
    twins.peek().is_some() && twins.all(same)
}

fn meaning(name: &str, values: Node, value: u32, width: u32) -> Option<String> {
    let named = |wanted: u32| {
        elements(values, "Val")
            .find(|node| node.attribute("value").and_then(number) == Some(wanted))
            .and_then(value_text)
    };
    if let Some(equation) = elements(values, "Equation").next() {
        let part = |name| equation.attribute(name).and_then(number);
        let address = value
            .checked_mul(part("multiplier")?)?
            .checked_add(part("offset")?)?;
        return Some(format!("{address:#010x}"));
    }
    if values.attribute("ByBit") == Some("true") {
        return by_bit(value, width, named);
    }
    named(value).or_else(|| {
        // Every other value is level 1, and the file names only one of them.
        let level_1 = name == "RDP" && width == 8;
        level_1.then(|| "Level 1, read protection".into())
    })
}

/// Each bit has the same meaning for another part, such as a sector.
fn by_bit(value: u32, width: u32, named: impl Fn(u32) -> Option<String>) -> Option<String> {
    let set: Vec<_> = (0..width).filter(|bit| value >> bit & 1 == 1).collect();
    let clear: Vec<_> = (0..width).filter(|bit| value >> bit & 1 == 0).collect();
    let part = |bits: &[u32], text: String| match bits.len() {
        all if all == width as usize => text,
        _ => {
            let bits: Vec<_> = bits.iter().map(u32::to_string).collect();
            format!("{text}: {}", bits.join(", "))
        }
    };
    let mut parts = Vec::new();
    for (bits, text) in [(clear, named(0)?), (set, named(1)?)] {
        if !bits.is_empty() {
            parts.push(part(&bits, text));
        }
    }
    Some(parts.join("; "))
}

fn elements<'a, 'i>(
    parent: Node<'a, 'i>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    parent.children().filter(move |n| n.has_tag_name(name))
}

fn text(parent: Node, name: &'static str) -> Option<String> {
    let text = clean(elements(parent, name).next()?.text()?);
    (!text.is_empty()).then_some(text)
}

/// The files name one value for level 1, with a remark for all the others.
fn value_text(node: Node) -> Option<String> {
    let text = clean(node.text()?);
    let remark = text.starts_with("or any value other than");
    let without = text.split_once(": ").filter(|_| remark);
    Some(without.map_or(text.clone(), |(_, meaning)| meaning.to_owned()))
}

/// The files have line breaks and many spaces inside of sentences.
fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn number(text: &str) -> Option<u32> {
    let text = text.trim();
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
    match hex {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written for this test, in the form of ST's files.
    fn file(conditions: &str) -> String {
        format!(
            r#"<Root><Device><Name>Example</Name><Configurations><Interface name="JTAG_SWD">
            <Configuration number="0x0"><Mode>{conditions}
              <ReadRegister address="0x100" mask="0x80000000" value="0x0"/></Mode></Configuration>
            <Configuration number="0xA"><Mode>
              <ReadRegister address="0x102" mask="0x00008000" value="0x8000"/></Mode></Configuration>
            </Interface></Configurations>
            <Peripherals><Peripheral><Name>Option Bytes</Name>
            <Bank interface="JTAG_SWD"><Category><Name>Protection</Name>
            <Field><Parameters address="0x100"/><AssignedBits>
              <Bit><Name>RDP (Present only here)</Name><BitOffset>0x8</BitOffset><BitWidth>0x8</BitWidth><Access>RW</Access>
                <Values><Val value="0xAA">Level 0,  no protection</Val><Val value="0xBB">or any value other than 0xAA and 0xCC: Level 1, x</Val><Val value="0xCC">Level 2</Val></Values></Bit>
              <Bit config="0,2"><Name>WRP</Name><BitOffset>0x10</BitOffset><BitWidth>0x4</BitWidth><Access>RW</Access>
                <Values ByBit="true"><Val value="0x0">protected</Val><Val value="0x1">open</Val></Values></Bit>
              <Bit config="10"><Name>PCROP</Name><BitOffset>0x10</BitOffset><BitWidth>0x4</BitWidth><Access>RW</Access></Bit>
              <Bit><Name>NEW</Name><BitOffset>0x0</BitOffset><BitWidth>0x1</BitWidth><Access>W</Access></Bit>
            </AssignedBits></Field>
            <Field><Parameters address="0x104"/><AssignedBits>
              <Bit><Name>START</Name><BitOffset>0x0</BitOffset><BitWidth>0x10</BitWidth><Access>R</Access>
                <Values><Equation multiplier="0x8" offset="0x08000000"/></Values></Bit>
            </AssignedBits></Field></Category></Bank>
            <Configuration config="0"><Bank interface="JTAG_SWD"><Category><Name>Open</Name>
            <Field><Parameters address="0x104"/><AssignedBits>
              <Bit><Name>LEVEL</Name><BitOffset>0x4</BitOffset><BitWidth>0x4</BitWidth><Access>RW</Access></Bit>
            </AssignedBits></Field></Category></Bank></Configuration>
            <Configuration config="10"><Bank interface="JTAG_SWD"><Category><Name>Secure</Name>
            <Field><Parameters address="0x200"/><AssignedBits>
              <Bit><Name>LEVEL</Name><BitOffset>0x4</BitOffset><BitWidth>0x4</BitWidth><Access>RW</Access></Bit>
            </AssignedBits></Field></Category></Bank></Configuration>
            <Bank interface="Bootloader"><Category><Name>Other</Name></Category></Bank>
            </Peripheral></Peripherals></Device></Root>"#
        )
    }

    fn read(conditions: &str, first: u32) -> Options {
        read_options(&file(conditions), &mut |address| match address {
            0x100 => Some(first),
            0x104 => Some(0x20),
            _ => None,
        })
        .unwrap()
    }

    fn list(options: &Options) -> Vec<(&str, u32, &str)> {
        let all = options.groups.iter().flat_map(|group| &group.options);
        all.map(|o| (o.name.as_str(), o.value, o.meaning.as_deref().unwrap_or("")))
            .collect()
    }

    #[test]
    fn explains_the_bits_of_this_variant() {
        let options = read("", 0x000D_AA00);
        assert_eq!(options.chip, "Example");
        let all = options.groups[0].options.iter();
        let writable: Vec<_> = all.map(|option| option.writable).collect();
        assert_eq!(writable, [true, true, false]);
        // With TrustZone, the other list counts, and its register is not here.
        assert!(read("", 0x800D_AA00).incomplete);
        assert!(!options.incomplete);
        assert_eq!(
            list(&options),
            [
                ("RDP", 0xAA, "Level 0, no protection"),
                ("WRP", 0xD, "protected: 1; open: 0, 2, 3"),
                ("START", 0x20, "0x08000100"),
                ("LEVEL", 2, ""),
            ]
        );
    }

    #[test]
    fn other_values_of_the_protection_are_level_1() {
        let options = read("", 0x800F_1200);
        assert_eq!(
            list(&options)[..2],
            [
                ("RDP", 0x12, "Level 1, read protection"),
                ("PCROP", 0xF, "")
            ]
        );
        assert_eq!(list(&read("", 0xCC00))[0].2, "Level 2");
        assert_eq!(list(&read("", 0xBB00))[0].2, "Level 1, x");
    }

    #[test]
    fn a_condition_that_needs_a_write_stays_unknown() {
        let options = read(r#"<WriteRegister address="0x200" value="0x2"/>"#, 0xAA00);
        assert!(options.incomplete);
        assert_eq!(list(&options).len(), 2, "{options:?}");
    }

    #[test]
    fn tells_what_could_not_be_read() {
        let options = read_options(&file(""), &mut |_| None).unwrap();
        assert!(options.incomplete && options.groups.is_empty());
    }

    /// The files of the user's installation, with a chip that has only zeros.
    #[test]
    fn reads_all_files_of_st() {
        for file in tools::option_byte_files() {
            let content = std::fs::read_to_string(&file).unwrap();
            let options = read_options(&content, &mut |_| Some(0)).unwrap();
            assert!(!options.chip.is_empty(), "{}", file.display());
        }
    }
}
