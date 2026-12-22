//! Shows bytes as values, and turns text into bytes.

use serde::{Deserialize, Serialize};

use crate::{
    Context, Error, Frame, Program, Result, error,
    expression::{At, Place, frame_register, number, register_bytes},
    types::{Kind, Type, TypeId},
};

/// Larger objects are read when they are opened.
const LARGEST: u32 = 4096;
/// Longest text shown for a pointer to characters.
const TEXT: u32 = 64;
const MOST_CHILDREN: u32 = 256;

/// How numbers are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Automatic,
    Hex,
    Binary,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Value {
    pub text: String,
    pub type_name: String,
    pub address: Option<u32>,
    /// For plots.
    pub number: Option<f64>,
    /// Members or elements.
    pub children: Vec<Child>,
    /// Whether it can be changed.
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Child {
    pub name: String,
    pub expression: String,
}

impl Program {
    pub fn type_by_name(&self, name: &str) -> Option<TypeId> {
        let types = &self.types.0;
        types.iter().position(|ty| ty.name.as_deref() == Some(name))
    }

    /// Types that expressions need, even if the program has none of them.
    pub(crate) fn add_basic_types(&mut self) {
        for (name, kind, size) in [
            ("uint8_t", Kind::Unsigned, 1),
            ("uint16_t", Kind::Unsigned, 2),
            ("uint32_t", Kind::Unsigned, 4),
            ("int8_t", Kind::Signed, 1),
            ("int16_t", Kind::Signed, 2),
            ("int32_t", Kind::Signed, 4),
            ("float", Kind::Float, 4),
        ] {
            if self.type_by_name(name).is_none() {
                self.types.0.push(Type {
                    name: Some(name.into()),
                    kind,
                    size,
                });
            }
        }
    }

    /// Number of bytes of a variable.
    pub fn size_of(&self, place: &Place) -> u32 {
        if place.pointers > 0 {
            4
        } else {
            self.types.size(place.ty)
        }
    }

    /// The content, or `None` if it does not exist here.
    pub(crate) fn bytes(
        &self,
        place: &Place,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<Option<Vec<u8>>> {
        let size = self.size_of(place);
        if size > LARGEST {
            return error("too large to show at once");
        }
        Ok(match &place.at {
            At::Memory(address) => {
                let mut bytes = vec![0; size as usize];
                if !context.memory(*address, &mut bytes) {
                    return error(format!("cannot read {address:#010x}"));
                }
                Some(bytes)
            }
            At::Register(number) => match frame {
                Some(frame) => register_bytes(frame, *number, size, context),
                None => context.register(*number).map(|v| v.to_le_bytes().to_vec()),
            },
            At::Bytes(bytes) => Some(bytes.clone()),
            At::Missing => None,
        })
    }

    /// The value as a whole number, or `None` if it does not exist here.
    pub fn integer(
        &self,
        place: &Place,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<Option<i64>> {
        let Some(bytes) = self.bytes(place, frame, context)? else {
            return Ok(None);
        };
        Ok(match self.kind_of(place) {
            Kind::Float | Kind::Struct(_) | Kind::Array { .. } => {
                return error("a whole number is needed here");
            }
            kind => Some(integer(&bytes, is_signed(&kind), place.bits)),
        })
    }

    pub(crate) fn kind_of(&self, place: &Place) -> Kind {
        if place.pointers > 0 {
            Kind::Pointer(place.ty)
        } else {
            self.types.kind(place.ty).clone()
        }
    }

    pub fn type_name(&self, place: &Place) -> String {
        let name = self.types.name(place.ty);
        match place.pointers {
            0 => name,
            count => format!("{name} {}", "*".repeat(count as usize)),
        }
    }

    /// Reads a variable and describes it. `expression` is the one that led to
    /// this place, and becomes part of the expressions of the members.
    pub fn value(
        &self,
        expression: &str,
        place: &Place,
        format: Format,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<Value> {
        let children = self.children(expression, place);
        let large = self.size_of(place) > LARGEST;
        let (text, number) = if large {
            ("{...}".into(), None)
        } else {
            match self.bytes(place, frame, context)? {
                None => ("not available here".into(), None),
                Some(bytes) => {
                    let text = self.text(place, &bytes, format, context);
                    (text, self.number_in(place, &bytes))
                }
            }
        };
        Ok(Value {
            text,
            type_name: self.type_name(place),
            address: place.address(),
            number,
            writable: children.is_empty() && matches!(place.at, At::Memory(_) | At::Register(_)),
            children,
        })
    }

    /// The value for a plot, from bytes that were read before.
    pub fn number_in(&self, place: &Place, bytes: &[u8]) -> Option<f64> {
        match self.kind_of(place) {
            Kind::Float => match *bytes {
                [a, b, c, d] => Some(f32::from_le_bytes([a, b, c, d]).into()),
                _ => Some(f64::from_le_bytes(bytes.try_into().ok()?)),
            },
            Kind::Struct(_) | Kind::Array { .. } | Kind::Void | Kind::Function => None,
            kind => Some(integer(bytes, is_signed(&kind), place.bits) as f64),
        }
    }

    fn children(&self, expression: &str, place: &Place) -> Vec<Child> {
        if matches!(place.at, At::Missing) {
            return Vec::new();
        }
        // `*p.x` would mean something else than `(*p).x`.
        let simple = expression
            .chars()
            .all(|c| c.is_alphanumeric() || "_.[]$:".contains(c) || c == '>' || c == '-');
        let base = if simple {
            expression.to_owned()
        } else {
            format!("({expression})")
        };
        match self.kind_of(place) {
            Kind::Struct(members) => {
                let mut children = Vec::new();
                self.members(&base, &members, &mut children, 0);
                children
            }
            Kind::Array { count, .. } => (0..count.min(MOST_CHILDREN))
                .map(|index| Child {
                    name: format!("[{index}]"),
                    expression: format!("{base}[{index}]"),
                })
                .collect(),
            Kind::Pointer(target) if place.pointers <= 1 => match self.types.kind(target) {
                Kind::Struct(members) => {
                    let mut children = Vec::new();
                    self.members(&format!("{base}-"), members, &mut children, 0);
                    for child in &mut children {
                        child.expression = child.expression.replacen("-.", "->", 1);
                    }
                    children
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// Members of structures without a name appear as if they were direct.
    fn members(
        &self,
        base: &str,
        members: &[crate::Member],
        children: &mut Vec<Child>,
        depth: u32,
    ) {
        for member in members {
            if !member.name.is_empty() {
                children.push(Child {
                    name: member.name.clone(),
                    expression: format!("{base}.{}", member.name),
                });
            } else if let Kind::Struct(inner) = self.types.kind(member.ty)
                && depth < 8
            {
                self.members(base, inner, children, depth + 1);
            }
        }
    }

    /// The value of a variable, from bytes that were read before.
    pub fn text_of(
        &self,
        place: &Place,
        bytes: &[u8],
        format: Format,
        context: &mut dyn Context,
    ) -> String {
        self.text(place, bytes, format, context)
    }

    pub(crate) fn text(
        &self,
        place: &Place,
        bytes: &[u8],
        format: Format,
        context: &mut dyn Context,
    ) -> String {
        let kind = self.kind_of(place);
        match &kind {
            Kind::Struct(members) => {
                // A short look inside, as far as it fits on one line.
                let mut parts = Vec::new();
                for member in members {
                    let ty = self.types.kind(member.ty);
                    if matches!(ty, Kind::Struct(_) | Kind::Array { .. }) || member.name.is_empty()
                    {
                        continue;
                    }
                    if parts.len() == 3 {
                        parts.push("...".into());
                        break;
                    }
                    let end = member.offset as usize + self.types.size(member.ty) as usize;
                    let Some(bytes) = bytes.get(member.offset as usize..end) else {
                        continue;
                    };
                    let inner = Place {
                        ty: member.ty,
                        pointers: 0,
                        at: At::Missing,
                        bits: member.bits,
                        fixed: false,
                    };
                    let text = self.scalar(&inner, ty, bytes, format);
                    parts.push(format!("{} {text}", member.name));
                }
                parts.join(", ")
            }
            Kind::Array { element, count } => match self.types.kind(*element) {
                Kind::Char => quoted(bytes),
                _ => format!("{count} elements"),
            },
            Kind::Pointer(target) => {
                let address = integer(bytes, false, None) as u32;
                let mut text = format!("{address:#010x}");
                if place.pointers <= 1 && matches!(self.types.kind(*target), Kind::Char) {
                    let letters = letters(address, context);
                    if !letters.is_empty() {
                        text = format!("{text} {}", quoted(&letters));
                    }
                } else if let Some((name, distance)) =
                    self.symbol_at(self.architecture.code(address))
                {
                    text = match distance {
                        0 => format!("{text} {name}"),
                        _ => format!("{text} {name}+{distance}"),
                    };
                }
                text
            }
            kind => self.scalar(place, kind, bytes, format),
        }
    }

    fn scalar(&self, place: &Place, kind: &Kind, bytes: &[u8], format: Format) -> String {
        let value = integer(bytes, is_signed(kind), place.bits);
        let width = place.bits.map_or(bytes.len() as u32 * 8, |(_, size)| size);
        match (kind, format) {
            (Kind::Float, Format::Automatic) => match self.number_in(place, bytes) {
                Some(number) if bytes.len() == 4 => float(number as f32),
                Some(number) => float(number),
                None => "?".into(),
            },
            (Kind::Void | Kind::Function | Kind::Declaration, _) => "no value".into(),
            (_, Format::Hex) => {
                let digits = width.div_ceil(4) as usize;
                format!("{:#0width$x}", mask(value, width), width = digits + 2)
            }
            (_, Format::Binary) => {
                format!(
                    "{:#0width$b}",
                    mask(value, width),
                    width = width as usize + 2
                )
            }
            (Kind::Bool, _) => (value != 0).to_string(),
            (Kind::Char, _) => match u8::try_from(value) {
                Ok(byte) if byte.is_ascii_graphic() || byte == b' ' => {
                    format!("{value} '{}'", char::from(byte))
                }
                _ => value.to_string(),
            },
            (Kind::Enum { values, .. }, _) => match values.iter().find(|(_, v)| *v == value) {
                Some((name, _)) => name.clone(),
                None => format!("{value} (no name)"),
            },
            (Kind::Pointer(_), _) => format!("{:#010x}", value as u32),
            _ => value.to_string(),
        }
    }

    /// Turns the text of a user into the bytes to write. Returns the address or
    /// register and the new content.
    pub fn assign(
        &self,
        place: &Place,
        text: &str,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<Write> {
        let text = text.trim();
        let kind = self.kind_of(place);
        let size = self.size_of(place) as usize;
        let wrong = || Error(format!("`{text}` does not fit `{}`", self.type_name(place)));
        let mut bytes = match &kind {
            Kind::Float if size == 4 => {
                let value: f32 = text.parse().map_err(|_| wrong())?;
                value.to_le_bytes().to_vec()
            }
            Kind::Float => {
                let value: f64 = text.parse().map_err(|_| wrong())?;
                value.to_le_bytes().to_vec()
            }
            Kind::Struct(_) | Kind::Array { .. } | Kind::Void | Kind::Function => {
                return error("only single values can be changed");
            }
            _ => {
                let named = match &kind {
                    Kind::Enum { values, .. } => {
                        let found = values.iter().find(|(name, _)| name == text);
                        found.map(|(_, value)| *value)
                    }
                    Kind::Bool => match text {
                        "true" => Some(1),
                        "false" => Some(0),
                        _ => None,
                    },
                    _ => None,
                };
                let letter = text
                    .strip_prefix('\'')
                    .and_then(|t| t.strip_suffix('\''))
                    .filter(|t| t.len() == 1)
                    .map(|t| i64::from(t.as_bytes()[0]));
                let negative = text.strip_prefix('-').and_then(|t| t.trim().parse().ok());
                let value: i64 = named
                    .or(letter)
                    .or(negative.map(|v: i64| -v))
                    .or_else(|| number(text).map(i64::from))
                    .or_else(|| text.parse().ok())
                    .ok_or_else(wrong)?;
                let width = place.bits.map_or(size as u32 * 8, |(_, size)| size);
                if width < 64 {
                    let limit = 1i64 << width;
                    if value >= limit || value < -(limit / 2) {
                        return Err(wrong());
                    }
                }
                if let Some((first, width)) = place.bits {
                    // The other bits stay as they are.
                    let whole = Place {
                        bits: None,
                        ..place.clone()
                    };
                    let old = self.bytes(&whole, frame, context)?.ok_or_else(wrong)?;
                    let old = integer(&old, false, None) as u64;
                    let field = ((1u64 << width) - 1) << first;
                    let new = old & !field | ((value as u64) << first) & field;
                    new.to_le_bytes().to_vec()
                } else {
                    value.to_le_bytes().to_vec()
                }
            }
        };
        bytes.truncate(size);
        match place.at {
            At::Memory(address) => Ok(Write::Memory(address, bytes)),
            At::Register(number) if frame.is_none_or(|f| f.top) && size <= 4 => {
                bytes.resize(4, 0);
                let value = u32::from_le_bytes(bytes.try_into().expect("four bytes"));
                Ok(Write::Register(number, value))
            }
            _ => error("this value cannot be changed here"),
        }
    }

    /// The return address of a function, for a step out of it.
    pub fn register_in(
        &self,
        frame: &Frame,
        number: u16,
        context: &mut dyn Context,
    ) -> Option<u32> {
        frame_register(frame, number, context)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Write {
    Memory(u32, Vec<u8>),
    Register(u16, u32),
}

fn is_signed(kind: &Kind) -> bool {
    matches!(kind, Kind::Signed | Kind::Enum { signed: true, .. })
}

fn mask(value: i64, width: u32) -> u64 {
    match width {
        64.. => value as u64,
        _ => value as u64 & ((1 << width) - 1),
    }
}

fn integer(bytes: &[u8], signed: bool, bits: Option<(u32, u32)>) -> i64 {
    let mut all = [0; 8];
    let length = bytes.len().min(8);
    all[..length].copy_from_slice(&bytes[..length]);
    let value = u64::from_le_bytes(all);
    let (first, width) = bits.unwrap_or((0, length as u32 * 8));
    if width == 0 || first >= 64 {
        return 0;
    }
    let unused = 64u32.saturating_sub(width);
    let top = (value >> first) << unused;
    if signed {
        (top as i64) >> unused
    } else {
        (top >> unused) as i64
    }
}

/// Very large and very small numbers are readable only with an exponent.
fn float<T: std::fmt::Display + std::fmt::LowerExp + Into<f64> + Copy>(value: T) -> String {
    let size = value.into().abs();
    if size != 0.0 && size.is_finite() && !(1e-4..1e9).contains(&size) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

/// Reads text in small parts, because it can be at the end of the memory.
fn letters(address: u32, context: &mut dyn Context) -> Vec<u8> {
    let mut letters = Vec::new();
    while address != 0 && letters.len() < TEXT as usize && !letters.contains(&0) {
        let mut part = [0; 4];
        let next = address.wrapping_add(letters.len() as u32);
        // Up to the next word, so that a part never crosses the end.
        let length = 4 - (next % 4) as usize;
        if !context.memory(next, &mut part[..length]) {
            break;
        }
        letters.extend(&part[..length]);
    }
    letters.truncate(TEXT as usize);
    letters
}

/// Text up to the first zero.
fn quoted(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let mut text = String::from_utf8_lossy(&bytes[..end])
        .escape_debug()
        .to_string();
    if end == bytes.len() && bytes.len() == TEXT as usize {
        text.push_str("...");
    }
    format!("\"{text}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_integers_and_bit_fields() {
        assert_eq!(integer(&[0xFF], true, None), -1);
        assert_eq!(integer(&[0xFF], false, None), 255);
        assert_eq!(integer(&[0b1011_0100], false, Some((2, 3))), 0b101);
        assert_eq!(integer(&[0b1011_0100], true, Some((2, 3))), -3);
    }

    #[test]
    fn floats_stay_readable() {
        assert_eq!(float(2994.5f32), "2994.5");
        assert_eq!(float(0.0f32), "0");
        assert_eq!(float(1.5e-9f64), "1.5e-9");
    }
}
