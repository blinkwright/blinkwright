//! Finds variables by expressions such as `motor.pid[2].gain` or
//! `*(uint32_t *)0x40020C14`.

use gimli::{EndianSlice, Evaluation, EvaluationResult, LittleEndian, Piece, Value as Number};

use crate::{
    Context, Error, Frame, Program, Result, Storage, Variable, error, register,
    types::{Kind, Member, TypeId},
};

/// A variable, or a part of one, and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub(crate) ty: TypeId,
    /// How many `*` follow the type. Types made by `&` or a cast have no entry
    /// of their own in the list.
    pub(crate) pointers: u32,
    pub(crate) at: At,
    pub(crate) bits: Option<(u32, u32)>,
    /// The address cannot change while the program runs.
    pub(crate) fixed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum At {
    Memory(u32),
    Register(u16),
    Bytes(Vec<u8>),
    /// The compiler removed it, or it does not exist here.
    Missing,
}

impl Place {
    pub fn address(&self) -> Option<u32> {
        match self.at {
            At::Memory(address) => Some(address),
            _ => None,
        }
    }

    /// Whether the variable stays at one address, so that it can be read at any
    /// time.
    pub fn is_fixed(&self) -> bool {
        self.fixed && self.address().is_some()
    }
}

impl Program {
    /// Finds what an expression means, seen from a function.
    pub fn place(
        &self,
        expression: &str,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<Place> {
        let mut parser = Parser::new(self, frame, context, expression);
        if parser.rest.is_empty() {
            return error("type the name of a variable");
        }
        let place = parser.unary(0)?;
        if !parser.rest.is_empty() {
            return error(format!("unexpected `{}` in `{expression}`", parser.rest));
        }
        Ok(place)
    }

    /// Names of the variables of a function, without duplicates.
    pub fn locals(&self, frame: &Frame) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for local in self.visible(frame) {
            if !names.contains(&local.name) {
                names.push(local.name.clone());
            }
        }
        names
    }

    fn visible<'p>(&'p self, frame: &'p Frame) -> impl Iterator<Item = &'p Variable> {
        let function = self.function_at(frame.lookup);
        function
            .into_iter()
            .flat_map(|function| &function.variables)
            .filter(|local| {
                local.owner == frame.inlined
                    && (local.scope.is_empty()
                        || local.scope.iter().any(|r| r.contains(&frame.lookup)))
            })
            .map(|local| &local.variable)
    }

    fn variable(
        &self,
        name: &str,
        frame: Option<&Frame>,
        context: &mut dyn Context,
    ) -> Result<Place> {
        // The innermost block comes last and hides the others.
        let local = frame.and_then(|frame| self.visible(frame).filter(|v| v.name == name).last());
        let variable = match local {
            Some(variable) => variable,
            None => match self.static_names.get(name) {
                Some(index) => &self.statics[*index],
                None => return error(format!("there is no variable `{name}` here")),
            },
        };
        let (at, fixed) = match (&variable.storage, frame) {
            (Storage::Static(address), _) => (At::Memory(*address), true),
            (Storage::Constant(bytes), _) => (At::Bytes(bytes.clone()), false),
            (Storage::Missing, _) | (_, None) => (At::Missing, false),
            (Storage::Expression(bytes), Some(frame)) => {
                (self.locate(bytes, frame, context), false)
            }
            (Storage::List(parts), Some(frame)) => {
                let part = parts.iter().find(|(r, _)| r.contains(&frame.lookup));
                let at = part.map(|(_, bytes)| self.locate(bytes, frame, context));
                (at.unwrap_or(At::Missing), false)
            }
        };
        Ok(Place {
            ty: variable.ty,
            pointers: 0,
            at,
            bits: None,
            fixed,
        })
    }

    /// Runs a DWARF expression.
    fn locate(&self, bytes: &[u8], frame: &Frame, context: &mut dyn Context) -> At {
        self.try_locate(bytes, frame, context, 0)
            .unwrap_or(At::Missing)
    }

    fn try_locate(
        &self,
        bytes: &[u8],
        frame: &Frame,
        context: &mut dyn Context,
        depth: u32,
    ) -> Option<At> {
        if depth > 2 {
            return None;
        }
        let encoding = gimli::Encoding {
            address_size: 4,
            format: gimli::Format::Dwarf32,
            version: 5,
        };
        let code = EndianSlice::new(bytes, LittleEndian);
        let mut evaluation = Evaluation::new(code, encoding);
        evaluation.set_max_iterations(1000);
        let mut state = evaluation.evaluate().ok()?;
        loop {
            state = match state {
                EvaluationResult::Complete => break,
                EvaluationResult::RequiresMemory { address, size, .. } => {
                    let mut bytes = [0; 8];
                    let size = usize::from(size).min(8);
                    if !context.memory(address as u32, &mut bytes[..size]) {
                        return None;
                    }
                    evaluation.resume_with_memory(Number::Generic(u64::from_le_bytes(bytes)))
                }
                EvaluationResult::RequiresRegister { register, .. } => {
                    let value = frame_register(frame, register.0, context)?;
                    evaluation.resume_with_register(Number::Generic(value.into()))
                }
                EvaluationResult::RequiresFrameBase => {
                    let function = self.function_at(frame.lookup)?;
                    let base = function.frame_base.as_ref()?;
                    let base = match self.try_locate(base, frame, context, depth + 1)? {
                        At::Memory(address) => address,
                        At::Register(number) => frame_register(frame, number, context)?,
                        _ => return None,
                    };
                    evaluation.resume_with_frame_base(base.into())
                }
                EvaluationResult::RequiresCallFrameCfa => {
                    evaluation.resume_with_call_frame_cfa(frame.cfa?.into())
                }
                EvaluationResult::RequiresRelocatedAddress(address) => {
                    evaluation.resume_with_relocated_address(address)
                }
                _ => return None,
            }
            .ok()?;
        }
        let pieces = evaluation.result();
        if let [piece] = pieces.as_slice()
            && piece.size_in_bits.is_none()
        {
            return Some(match piece.location {
                gimli::Location::Address { address } => At::Memory(address as u32),
                gimli::Location::Register { register } => At::Register(register.0),
                gimli::Location::Value { value } => At::Bytes(number_bytes(value)),
                gimli::Location::Bytes { value } => At::Bytes(value.slice().to_vec()),
                _ => At::Missing,
            });
        }
        // Parts in several registers. All of them must be known.
        let mut bytes = Vec::new();
        for piece in pieces {
            bytes.extend(piece_bytes(&piece, frame, context)?);
        }
        Some(At::Bytes(bytes))
    }
}

fn piece_bytes(
    piece: &Piece<EndianSlice<'_, LittleEndian>>,
    frame: &Frame,
    context: &mut dyn Context,
) -> Option<Vec<u8>> {
    let size = (piece.size_in_bits? / 8) as usize;
    // Clang describes `s1` as the second half of `d0`.
    let skipped = piece.bit_offset.unwrap_or(0);
    if !skipped.is_multiple_of(8) {
        return None;
    }
    let skipped = (skipped / 8) as usize;
    let all = skipped.checked_add(size).filter(|all| *all <= 1 << 16)?;
    let mut bytes = match piece.location {
        gimli::Location::Register { register } => {
            register_bytes(frame, register.0, all as u32, context)?
        }
        gimli::Location::Address { address } => {
            let mut bytes = vec![0; all];
            context
                .memory(address as u32, &mut bytes)
                .then_some(bytes)?
        }
        gimli::Location::Value { value } => number_bytes(value),
        _ => return None,
    };
    bytes.resize(all, 0);
    bytes.drain(..skipped);
    Some(bytes)
}

fn number_bytes(value: Number) -> Vec<u8> {
    match value {
        Number::F32(value) => value.to_le_bytes().to_vec(),
        Number::F64(value) => value.to_le_bytes().to_vec(),
        other => {
            let value = other.to_u64(u64::MAX).unwrap_or(0);
            value.to_le_bytes().to_vec()
        }
    }
}

/// The value of a register as the function sees it.
pub(crate) fn frame_register(frame: &Frame, number: u16, context: &mut dyn Context) -> Option<u32> {
    match frame.registers.get(&number) {
        Some(value) => Some(*value),
        None if frame.top => context.register(number),
        None => None,
    }
}

/// Large values continue in the next register.
pub(crate) fn register_bytes(
    frame: &Frame,
    number: u16,
    size: u32,
    context: &mut dyn Context,
) -> Option<Vec<u8>> {
    let first = match number {
        register::D0..272 => register::S0 + (number - register::D0) * 2,
        number => number,
    };
    let mut bytes = Vec::new();
    for index in 0..size.div_ceil(4).min(8) as u16 {
        let value = frame_register(frame, first + index, context)?;
        bytes.extend(value.to_le_bytes());
    }
    Some(bytes)
}

pub(crate) struct Parser<'a> {
    program: &'a Program,
    frame: Option<&'a Frame>,
    context: &'a mut dyn Context,
    text: &'a str,
    /// What was not read yet.
    pub(crate) rest: &'a str,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(
        program: &'a Program,
        frame: Option<&'a Frame>,
        context: &'a mut dyn Context,
        text: &'a str,
    ) -> Self {
        Self {
            program,
            frame,
            context,
            text,
            rest: text.trim_start(),
        }
    }

    fn take(&mut self, token: &str) -> bool {
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest.trim_start();
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, token: &str) -> Result<()> {
        if self.take(token) {
            return Ok(());
        }
        error(format!("`{token}` is missing in `{}`", self.text))
    }

    fn word(&mut self) -> Option<&'a str> {
        let allowed = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let mut end = self.rest.find(|c| !allowed(c)).unwrap_or(self.rest.len());
        // Names in C++ namespaces.
        while let Some(more) = self.rest[end..].strip_prefix("::") {
            end += 2 + more.find(|c| !allowed(c)).unwrap_or(more.len());
        }
        let (word, rest) = self.rest.split_at(end);
        if word.is_empty() {
            return None;
        }
        self.rest = rest.trim_start();
        Some(word)
    }

    /// A variable with everything that belongs to it, but without the operators
    /// between two values.
    pub(crate) fn unary(&mut self, depth: u32) -> Result<Place> {
        if depth > 32 {
            return error("the expression is too deep");
        }
        if self.take("*") {
            let place = self.unary(depth + 1)?;
            return self.dereference(&place);
        }
        if self.take("&") {
            let place = self.unary(depth + 1)?;
            let Some(address) = place.address() else {
                return error("this variable is not in memory, so it has no address");
            };
            return Ok(Place {
                pointers: place.pointers + 1,
                at: At::Bytes(address.to_le_bytes().to_vec()),
                bits: None,
                ..place
            });
        }
        let before = self.rest;
        if self.take("(") {
            if let Some((ty, pointers)) = self.type_name() {
                let value = self.unary(depth + 1)?;
                return self.cast(&value, ty, pointers);
            }
            self.rest = before;
        }
        self.postfix(depth)
    }

    /// `uint32_t *)`, after the opening bracket.
    fn type_name(&mut self) -> Option<(TypeId, u32)> {
        let mut words = Vec::new();
        while let Some(word) = self.word() {
            if !matches!(word, "volatile" | "const" | "struct" | "enum" | "union") {
                words.push(word);
            }
        }
        let mut pointers = 0;
        while self.take("*") {
            pointers += 1;
        }
        let ty = self.program.type_by_name(&words.join(" "))?;
        self.take(")").then_some((ty, pointers))
    }

    fn cast(&mut self, value: &Place, ty: TypeId, pointers: u32) -> Result<Place> {
        let size = if pointers > 0 {
            4
        } else {
            self.program.types.size(ty)
        };
        let array = matches!(self.program.types.kind(value.ty), Kind::Array { .. });
        let mut bytes = match value.address() {
            // The name of an array is the address of its first element.
            Some(address) if array && value.pointers == 0 => address.to_le_bytes().to_vec(),
            _ => self
                .program
                .bytes(value, self.frame, self.context)?
                .ok_or_else(|| Error("the value is not available".into()))?,
        };
        bytes.resize(size as usize, 0);
        Ok(Place {
            ty,
            pointers,
            at: At::Bytes(bytes),
            bits: None,
            fixed: value.fixed && matches!(value.at, At::Bytes(_)),
        })
    }

    fn postfix(&mut self, depth: u32) -> Result<Place> {
        let mut place = self.primary(depth)?;
        loop {
            if self.take("->") {
                let target = self.dereference(&place)?;
                place = self.member(target)?;
            } else if self.take(".") {
                place = self.member(place)?;
            } else if self.take("[") {
                let index = self.unary(depth + 1)?;
                self.expect("]")?;
                place = self.element(place, &index)?;
            } else {
                return Ok(place);
            }
        }
    }

    fn primary(&mut self, depth: u32) -> Result<Place> {
        if self.take("(") {
            let place = self.unary(depth + 1)?;
            self.expect(")")?;
            return Ok(place);
        }
        let Some(word) = self.word() else {
            return error(format!("a name is missing in `{}`", self.text));
        };
        if let Some(number) = number(word) {
            return Ok(self.constant(number));
        }
        if let Some(name) = word.strip_prefix('$') {
            let number = self.program.architecture.register(name);
            let number = number.ok_or_else(|| Error(format!("there is no register `{word}`")))?;
            let mut place = self.constant(0);
            place.at = At::Register(number);
            place.fixed = false;
            return Ok(place);
        }
        self.program.variable(word, self.frame, self.context)
    }

    fn constant(&self, value: u32) -> Place {
        let ty = self.program.type_by_name("uint32_t");
        Place {
            ty: ty.expect("always in the list"),
            pointers: 0,
            at: At::Bytes(value.to_le_bytes().to_vec()),
            bits: None,
            fixed: true,
        }
    }

    fn number(&mut self, place: &Place) -> Result<i64> {
        let value = self.program.integer(place, self.frame, self.context)?;
        value.ok_or_else(|| Error("the value is not available".into()))
    }

    fn dereference(&mut self, place: &Place) -> Result<Place> {
        let types = &self.program.types;
        let (ty, pointers) = match types.kind(place.ty) {
            _ if place.pointers > 0 => (place.ty, place.pointers - 1),
            Kind::Pointer(target) => (*target, 0),
            // The name of an array is also the address of its first element.
            Kind::Array { element, .. } => {
                return Ok(Place {
                    ty: *element,
                    ..place.clone()
                });
            }
            _ => {
                let name = types.name(place.ty);
                return error(format!("`{name}` is not a pointer"));
            }
        };
        let address = self.number(place)? as u32;
        Ok(Place {
            ty,
            pointers,
            at: At::Memory(address),
            bits: None,
            // The pointer itself is a constant: it was written as a number.
            fixed: place.fixed && matches!(place.at, At::Bytes(_)),
        })
    }

    fn member(&mut self, place: Place) -> Result<Place> {
        let Some(name) = self.word() else {
            return error(format!(
                "the name of a member is missing in `{}`",
                self.text
            ));
        };
        let types = &self.program.types;
        if place.pointers == 0
            && let Some(member) = find_member(self.program, place.ty, name, 0)
        {
            return Ok(Place {
                ty: member.ty,
                pointers: 0,
                at: offset_by(place.at, member.offset),
                bits: member.bits,
                fixed: place.fixed,
            });
        }
        let ty = types.name(place.ty);
        if place.pointers > 0 || matches!(types.kind(place.ty), Kind::Pointer(_)) {
            return error(format!("this is a pointer: write `->{name}`"));
        }
        error(format!("`{ty}` has no member `{name}`"))
    }

    fn element(&mut self, place: Place, index: &Place) -> Result<Place> {
        let index = self.number(index)?;
        if let (0, Kind::Array { element, count }) =
            (place.pointers, self.program.types.kind(place.ty))
        {
            // Arrays at the end of a structure can have no length.
            if *count > 0 && !(0..i64::from(*count)).contains(&index) {
                return error(format!("the last element is {}", count - 1));
            }
            let size = self.program.types.size(*element);
            return Ok(Place {
                ty: *element,
                at: offset_by(place.at, (index as u32).wrapping_mul(size)),
                ..place
            });
        }
        let first = self.dereference(&place)?;
        let size = if first.pointers > 0 {
            4
        } else {
            self.program.types.size(first.ty)
        };
        Ok(Place {
            at: offset_by(first.at, (index as u32).wrapping_mul(size)),
            ..first
        })
    }
}

/// Also looks into structures without a name. The offset is from the outermost.
fn find_member(program: &Program, ty: TypeId, name: &str, depth: u32) -> Option<Member> {
    let Kind::Struct(members) = program.types.kind(ty) else {
        return None;
    };
    if let Some(member) = members.iter().find(|member| member.name == name) {
        return Some(member.clone());
    }
    if depth > 8 {
        return None;
    }
    let mut unnamed = members.iter().filter(|member| member.name.is_empty());
    unnamed.find_map(|outer| {
        let mut member = find_member(program, outer.ty, name, depth + 1)?;
        member.offset += outer.offset;
        Some(member)
    })
}

fn offset_by(at: At, offset: u32) -> At {
    match at {
        At::Memory(address) => At::Memory(address.wrapping_add(offset)),
        At::Bytes(bytes) => At::Bytes(bytes.get(offset as usize..).unwrap_or(&[]).to_vec()),
        // Only small structures are in registers, and their first part is there.
        At::Register(number) if offset == 0 => At::Register(number),
        _ => At::Missing,
    }
}

pub(crate) fn number(text: &str) -> Option<u32> {
    let digits = text.trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u32::from_str_radix(hex.trim_end_matches(['u', 'U', 'l', 'L']), 16).ok();
    }
    if let Some(binary) = digits.strip_prefix("0b") {
        return u32::from_str_radix(binary, 2).ok();
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Registers;

    impl Context for Registers {
        fn memory(&mut self, _: u32, _: &mut [u8]) -> bool {
            false
        }

        fn register(&mut self, number: u16) -> Option<u32> {
            Some(number.into())
        }
    }

    #[test]
    fn reads_a_part_of_a_register() {
        let frame = Frame {
            top: true,
            ..Frame::default()
        };
        let piece = |offset| Piece {
            size_in_bits: Some(32),
            bit_offset: offset,
            location: gimli::Location::Register {
                register: gimli::Register(register::D0 + 1),
            },
        };
        let read = |offset| piece_bytes(&piece(offset), &frame, &mut Registers);
        let single = |number: u16| Some(u32::from(register::S0 + number).to_le_bytes().to_vec());
        assert_eq!(read(None), single(2));
        assert_eq!(read(Some(32)), single(3));
        assert_eq!(read(Some(3)), None);
    }
}
