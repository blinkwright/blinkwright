//! Reads CMSIS-SVD files.

use std::collections::HashMap;

use roxmltree::{Document, Node};

use crate::{Choice, Device, Error, Field, Peripheral, Register, Result, effects};

/// Protects against files that refer to themselves.
const DEEPEST: usize = 8;

/// What elements take over from the one around them.
#[derive(Clone, Copy)]
struct Defaults<'a> {
    size: u32,
    access: &'a str,
    /// Whether the file says that reading changes something.
    read_action: bool,
}

impl<'a> Defaults<'a> {
    fn inside(mut self, node: Node<'a, '_>) -> Result<Self> {
        if let Some(size) = number(node, "size")? {
            self.size = size;
        }
        if let Some(access) = text(node, "access") {
            self.access = access;
        }
        self.read_action |= text(node, "readAction").is_some();
        Ok(self)
    }

    fn readable(&self) -> bool {
        !self.access.starts_with("write")
    }

    fn writable(&self) -> bool {
        self.access != "read-only"
    }
}

pub fn parse(content: &str) -> Result<Device> {
    let document = Document::parse(content).map_err(|error| Error(error.to_string()))?;
    let root = document.root_element();
    if !root.has_tag_name("device") {
        return Err(Error("this is not a description of a chip".into()));
    }
    let defaults = Defaults {
        size: 32,
        access: "read-write",
        read_action: false,
    }
    .inside(root)?;
    let nodes: Vec<_> = child(root, "peripherals")
        .into_iter()
        .flat_map(|list| elements(list, "peripheral"))
        .collect();
    let by_name: HashMap<_, _> = nodes
        .iter()
        .filter_map(|node| Some((text(*node, "name")?, *node)))
        .collect();
    let mut device = Device {
        name: text(root, "name").unwrap_or_default().to_owned(),
        peripherals: Vec::new(),
    };
    for node in nodes {
        let base = node
            .attribute("derivedFrom")
            .and_then(|name| by_name.get(name).copied());
        let defaults = match base {
            Some(base) => defaults.inside(base)?,
            None => defaults,
        }
        .inside(node)?;
        let address = number(node, "baseAddress")?
            .ok_or_else(|| Error("a peripheral has no address".into()))?;
        // A derived peripheral has its own registers only if they differ.
        let registers = child(node, "registers").or_else(|| child(base?, "registers"));
        for (index, offset) in repetitions(node)? {
            let mut peripheral = Peripheral {
                name: name(node, &index),
                description: text(node, "description")
                    .or_else(|| text(base?, "description"))
                    .map(one_line)
                    .unwrap_or_default(),
                address: address.wrapping_add(offset),
                registers: Vec::new(),
            };
            if let Some(list) = registers {
                read_registers(list, &mut peripheral, offset, "", defaults, 0, address)?;
            }
            peripheral
                .registers
                .sort_by_key(|register| register.address);
            device.peripherals.push(peripheral);
        }
    }
    device
        .peripherals
        .sort_by_cached_key(|peripheral| natural(&peripheral.name));
    Ok(device)
}

/// Reads the registers of a peripheral or of a cluster in it.
fn read_registers(
    list: Node,
    peripheral: &mut Peripheral,
    offset: u32,
    prefix: &str,
    defaults: Defaults,
    depth: usize,
    base: u32,
) -> Result<()> {
    if depth > DEEPEST {
        return Err(Error("registers are nested too deeply".into()));
    }
    for node in list.children().filter(Node::is_element) {
        let cluster = node.has_tag_name("cluster");
        if !cluster && !node.has_tag_name("register") {
            continue;
        }
        let parent = node.attribute("derivedFrom").and_then(|name| {
            let kind = node.tag_name().name();
            // A path names the place. The last part is enough within a list.
            let name = name.rsplit('.').next()?;
            elements(list, kind).find(|other| text(*other, "name") == Some(name))
        });
        let defaults = match parent {
            Some(parent) => defaults.inside(parent)?,
            None => defaults,
        };
        let inner = defaults.inside(node)?;
        let place = number(node, "addressOffset")?
            .ok_or_else(|| Error(format!("{}: no address", peripheral.name)))?;
        for (index, step) in repetitions(node)? {
            let full = format!("{prefix}{}", name(node, &index));
            let offset = offset.wrapping_add(place).wrapping_add(step);
            if cluster {
                let prefix = format!("{full}_");
                let list = parent.filter(|_| child(node, "register").is_none());
                let list = list.unwrap_or(node);
                read_registers(list, peripheral, offset, &prefix, inner, depth + 1, base)?;
                continue;
            }
            let fields = child(node, "fields").or_else(|| child(parent?, "fields"));
            let mut register = Register {
                description: text(node, "description")
                    .or_else(|| text(parent?, "description"))
                    .map(one_line)
                    .unwrap_or_default(),
                address: base.wrapping_add(offset),
                size: inner.size,
                readable: inner.readable(),
                writable: inner.writable(),
                changes_when_read: inner.read_action
                    || effects::changes_when_read(&peripheral.name, &full),
                fields: Vec::new(),
                name: full,
            };
            if let Some(list) = fields {
                read_fields(list, &mut register, inner)?;
            }
            peripheral.registers.push(register);
        }
    }
    Ok(())
}

fn read_fields(list: Node, register: &mut Register, defaults: Defaults) -> Result<()> {
    for node in elements(list, "field") {
        let inner = defaults.inside(node)?;
        let (offset, width) = bits(node)?;
        if width == 0 || offset.saturating_add(width) > 32 {
            return Err(Error(format!("{}: wrong bits", register.name)));
        }
        register.changes_when_read |= inner.read_action;
        let choices = choices(list, node)?;
        for (index, step) in repetitions(node)? {
            let offset = offset.saturating_add(step);
            if offset.saturating_add(width) > 32 {
                return Err(Error(format!("{}: wrong bits", register.name)));
            }
            register.fields.push(Field {
                name: name(node, &index),
                description: text(node, "description").map(one_line).unwrap_or_default(),
                offset,
                width,
                writable: register.writable && inner.writable(),
                choices: choices.clone(),
            });
        }
    }
    register
        .fields
        .sort_by_key(|field| std::cmp::Reverse(field.offset));
    Ok(())
}

/// The lowest bit and the number of bits, which can be written in three ways.
fn bits(node: Node) -> Result<(u32, u32)> {
    let wrong = || Error("a field has no bits".into());
    if let Some(offset) = number(node, "bitOffset")? {
        return Ok((offset, number(node, "bitWidth")?.unwrap_or(1)));
    }
    let (high, low) = if let Some(range) = text(node, "bitRange") {
        let range = range.trim_matches(['[', ']']);
        let (high, low) = range.split_once(':').ok_or_else(wrong)?;
        let part = |text: &str| text.trim().parse().map_err(|_| wrong());
        (part(high)?, part(low)?)
    } else {
        let low = number(node, "lsb")?.ok_or_else(wrong)?;
        (number(node, "msb")?.ok_or_else(wrong)?, low)
    };
    let width = u32::checked_sub(high, low).ok_or_else(wrong)?;
    Ok((low, width.saturating_add(1)))
}

fn choices(list: Node, field: Node) -> Result<Vec<Choice>> {
    let Some(mut values) = child(field, "enumeratedValues") else {
        return Ok(Vec::new());
    };
    if let Some(wanted) = values.attribute("derivedFrom") {
        let wanted = wanted.rsplit('.').next().unwrap_or(wanted);
        let found = list
            .descendants()
            .filter(|node| node.has_tag_name("enumeratedValues"))
            .find(|node| text(*node, "name") == Some(wanted));
        values = found.unwrap_or(values);
    }
    let mut choices = Vec::new();
    for node in elements(values, "enumeratedValue") {
        // A value for all others, or with free bits, has no number.
        let Some(value) = text(node, "value").and_then(parse_number) else {
            continue;
        };
        choices.push(Choice {
            value,
            name: text(node, "name").unwrap_or_default().to_owned(),
            description: text(node, "description").map(one_line).unwrap_or_default(),
        });
    }
    Ok(choices)
}

/// The index and offset of each element that this node stands for.
fn repetitions(node: Node) -> Result<Vec<(String, u32)>> {
    let Some(count) = number(node, "dim")? else {
        return Ok(vec![(String::new(), 0)]);
    };
    if count > 4096 {
        return Err(Error("too many elements".into()));
    }
    let step = number(node, "dimIncrement")?.unwrap_or(0);
    let names = text(node, "dimIndex").map(indices).unwrap_or_default();
    let name = |index: u32| {
        let name = names.get(index as usize).cloned();
        name.unwrap_or_else(|| index.to_string())
    };
    let all = 0..count;
    Ok(all.map(|i| (name(i), i.wrapping_mul(step))).collect())
}

/// `A,B,C` or `3-6`.
fn indices(text: &str) -> Vec<String> {
    if let Some((first, last)) = text.split_once('-')
        && let (Ok(first), Ok(last)) = (first.trim().parse::<u32>(), last.trim().parse::<u32>())
    {
        return (first..=last)
            .take(4096)
            .map(|index| index.to_string())
            .collect();
    }
    text.split(',').map(|part| part.trim().to_owned()).collect()
}

fn name(node: Node, index: &str) -> String {
    let name = text(node, "name").unwrap_or_default();
    name.replace("[%s]", index).replace("%s", index)
}

/// Sorts `TIM2` before `TIM10`.
fn natural(name: &str) -> (String, u32, String) {
    let digits = name
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(name.len());
    let (start, rest) = name.split_at(digits);
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let number = rest[..end].parse().unwrap_or(0);
    (start.to_owned(), number, rest[end..].to_owned())
}

fn elements<'a, 'i>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |node| node.has_tag_name(name))
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|node| node.has_tag_name(name))
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let text = child(node, name)?.text()?.trim();
    (!text.is_empty()).then_some(text)
}

fn number(node: Node, name: &str) -> Result<Option<u32>> {
    let Some(text) = text(node, name) else {
        return Ok(None);
    };
    let number = parse_number(text);
    number
        .map(Some)
        .ok_or_else(|| Error(format!("`{text}` is not a number")))
}

fn parse_number(text: &str) -> Option<u32> {
    let text = text.trim().trim_start_matches('+');
    let digits = |prefix: [&str; 2]| prefix.iter().find_map(|p| text.strip_prefix(p));
    if let Some(digits) = digits(["0x", "0X"]) {
        u32::from_str_radix(digits, 16).ok()
    } else if let Some(digits) = digits(["0b", "0B"]).or_else(|| text.strip_prefix('#')) {
        u32::from_str_radix(digits, 2).ok()
    } else {
        text.parse().ok()
    }
}

/// Descriptions are wrapped in the file.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use crate::{Device, Error};

    const CHIP: &str = r##"<device><name>TEST</name><size>32</size><peripherals>
        <peripheral><name>UART10</name><baseAddress>0x40001000</baseAddress>
          <description>Serial
             port</description>
          <registers>
            <register><name>CR</name><addressOffset>4</addressOffset><fields>
              <field><name>EN</name><bitOffset>0</bitOffset></field>
              <field><name>MODE</name><bitRange>[5:4]</bitRange><enumeratedValues>
                <enumeratedValue><name>Fast</name><value>#10</value></enumeratedValue>
                <enumeratedValue><name>Other</name><isDefault>true</isDefault></enumeratedValue>
              </enumeratedValues></field>
            </fields></register>
            <register><name>SR</name><addressOffset>0</addressOffset>
              <access>read-only</access><readAction>clear</readAction></register>
            <register><name>DATA%s</name><dim>2</dim><dimIncrement>4</dimIncrement>
              <dimIndex>A,B</dimIndex><addressOffset>0x10</addressOffset><size>8</size>
              <access>write-only</access></register>
            <cluster><name>CH[%s]</name><dim>2</dim><dimIncrement>0x10</dimIncrement>
              <addressOffset>0x20</addressOffset>
              <register><name>LEN</name><addressOffset>4</addressOffset></register></cluster>
          </registers></peripheral>
        <peripheral derivedFrom="UART10"><name>UART2</name>
          <baseAddress>0x40002000</baseAddress></peripheral>
        </peripherals></device>"##;

    #[test]
    fn reads_every_kind_of_element() {
        let device = Device::parse(CHIP).unwrap();
        let names: Vec<_> = device.peripherals.iter().map(|p| &p.name).collect();
        assert_eq!(names, ["UART2", "UART10"]);
        let copy = device.peripheral("uart2").unwrap();
        assert_eq!(copy.description, "Serial port");
        let list: Vec<_> = copy
            .registers
            .iter()
            .map(|r| (r.name.as_str(), r.address - 0x4000_2000, r.size))
            .collect();
        assert_eq!(
            list,
            [
                ("SR", 0, 32),
                ("CR", 4, 32),
                ("DATAA", 0x10, 8),
                ("DATAB", 0x14, 8),
                ("CH0_LEN", 0x24, 32),
                ("CH1_LEN", 0x34, 32),
            ]
        );
        let status = copy.register("SR").unwrap();
        assert!(status.changes_when_read && status.readable && !status.writable);
        assert!(!copy.register("DATAA").unwrap().readable);
        let control = copy.register("CR").unwrap();
        assert!(!control.changes_when_read);
        let mode = control.field("mode").unwrap();
        assert_eq!((mode.offset, mode.width, mode.mask()), (4, 2, 0x30));
        assert_eq!(mode.value(0x21), 2);
        assert_eq!((mode.choices.len(), mode.choices[0].value), (1, 2));
    }

    #[test]
    fn refuses_other_files() {
        assert!(Device::parse("<html/>").is_err());
        assert!(Device::parse("<device").is_err());
        let wrong = CHIP.replace("[5:4]", "[4:40]");
        assert!(matches!(Device::parse(&wrong), Err(Error(_))));
    }
}
