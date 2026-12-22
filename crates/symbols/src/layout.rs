//! Shows a range of memory as the variables that are in it.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{
    Context, Format, Program, Storage,
    expression::{At, Place},
    types::{Kind, TypeId},
};

const MOST_CELLS: usize = 2048;
/// Bytes shown where no variable is.
const SHOWN: usize = 8;

/// A variable that has no parts, or a part of a larger one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// An expression such as `motor.pid[2].gain`. Empty where no variable is.
    pub name: String,
    pub type_name: String,
    pub address: u32,
    pub size: u32,
    pub text: String,
}

/// What a walk through the types looks for.
struct Search {
    range: Range<u64>,
    found: Vec<(String, u32, Place)>,
}

impl Search {
    fn touches(&self, address: u32, size: u32) -> bool {
        let start = u64::from(address);
        let end = start + u64::from(size);
        size > 0 && start < self.range.end && end > self.range.start
    }
}

impl Program {
    /// Describes memory that was read before. Places between the variables are
    /// in the list too, so that nothing in the range is left out.
    pub fn cells(
        &self,
        address: u32,
        data: &[u8],
        format: Format,
        context: &mut dyn Context,
    ) -> Vec<Cell> {
        let start = u64::from(address);
        let mut search = Search {
            range: start..start + data.len() as u64,
            found: Vec::new(),
        };
        for variable in &self.statics {
            if let Storage::Static(at) = variable.storage {
                self.search(&variable.name, variable.ty, at, None, 0, &mut search);
            }
        }
        // Members of a union begin at the same address and keep their order.
        search.found.sort_by_key(|(_, address, _)| *address);
        let mut cells = Vec::new();
        let mut next = start;
        for (name, at, place) in search.found {
            if u64::from(at) > next {
                cells.push(gap(address, next, u64::from(at), data));
            }
            let size = self.size_of(&place);
            next = next.max(u64::from(at) + u64::from(size));
            // Read at once with the others, if all of it is there.
            let known = at.checked_sub(address).map(|start| start as usize);
            let known = known.and_then(|start| data.get(start..start + size as usize));
            let bytes = match known {
                Some(bytes) => Some(bytes.to_vec()),
                None => self.bytes(&place, None, context).ok().flatten(),
            };
            let text = match bytes {
                Some(bytes) => self.text(&place, &bytes, format, context),
                None => "cannot be read".into(),
            };
            cells.push(Cell {
                name,
                type_name: self.type_name(&place),
                address: at,
                size,
                text,
            });
        }
        if next < search.range.end {
            cells.push(gap(address, next, search.range.end, data));
        }
        cells
    }

    /// Collects the parts without parts of their own.
    fn search(
        &self,
        name: &str,
        ty: TypeId,
        address: u32,
        bits: Option<(u32, u32)>,
        depth: u32,
        search: &mut Search,
    ) {
        let whole = self.types.size(ty);
        if !search.touches(address, whole) || search.found.len() >= MOST_CELLS || depth > 16 {
            return;
        }
        match self.types.kind(ty) {
            Kind::Struct(members) if !members.is_empty() => {
                for member in members {
                    let name = match member.name.as_str() {
                        "" => name.to_owned(),
                        member => format!("{name}.{member}"),
                    };
                    let at = address.wrapping_add(member.offset);
                    self.search(&name, member.ty, at, member.bits, depth + 1, search);
                }
            }
            Kind::Array { element, count } if *self.types.kind(*element) != Kind::Char => {
                let size = u64::from(self.types.size(*element)).max(1);
                let before = search.range.start.saturating_sub(u64::from(address)) / size;
                let behind = (search.range.end - u64::from(address).min(search.range.end))
                    .div_ceil(size)
                    .min(u64::from(*count));
                for index in before..behind {
                    let at = address.wrapping_add((index * size) as u32);
                    let name = format!("{name}[{index}]");
                    self.search(&name, *element, at, None, depth + 1, search);
                }
            }
            _ => {
                let place = Place {
                    ty,
                    pointers: 0,
                    at: At::Memory(address),
                    bits,
                    fixed: true,
                };
                search.found.push((name.to_owned(), address, place));
            }
        }
    }
}

/// Bytes that belong to no variable.
fn gap(address: u32, start: u64, end: u64, data: &[u8]) -> Cell {
    let from = (start - u64::from(address)) as usize;
    let size = (end - start) as usize;
    let bytes = data.iter().skip(from).take(size.min(SHOWN));
    let mut text: Vec<_> = bytes.map(|byte| format!("{byte:02X}")).collect();
    if size > SHOWN {
        text.push("…".into());
    }
    Cell {
        name: String::new(),
        type_name: String::new(),
        address: start as u32,
        size: size as u32,
        text: text.join(" "),
    }
}
