//! Types of the program, in one list that refers to itself by number.

pub type TypeId = usize;

#[derive(Clone, Debug)]
pub struct Type {
    pub name: Option<String>,
    pub kind: Kind,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Void,
    Signed,
    Unsigned,
    Float,
    Bool,
    Char,
    Pointer(TypeId),
    Array {
        element: TypeId,
        count: u32,
    },
    Struct(Vec<Member>),
    Enum {
        values: Vec<(String, i64)>,
        signed: bool,
    },
    /// Another name, or the same type with `const` or `volatile`.
    Alias(TypeId),
    Function,
    /// Declared here and defined in another file.
    Declaration,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    pub ty: TypeId,
    pub offset: u32,
    /// First bit and number of bits, counted from `offset`.
    pub bits: Option<(u32, u32)>,
}

#[derive(Default)]
pub(crate) struct Types(pub Vec<Type>);

impl Types {
    /// Follows other names to the type itself.
    pub fn resolve(&self, mut id: TypeId) -> (TypeId, &Type) {
        // A damaged file could contain a circle.
        for _ in 0..64 {
            match &self.0[id].kind {
                Kind::Alias(target) => id = *target,
                _ => break,
            }
        }
        (id, &self.0[id])
    }

    pub fn kind(&self, id: TypeId) -> &Kind {
        &self.resolve(id).1.kind
    }

    pub fn size(&self, id: TypeId) -> u32 {
        let (_, ty) = self.resolve(id);
        match ty.kind {
            Kind::Array { element, count } => self.size(element).saturating_mul(count),
            _ => ty.size,
        }
    }

    /// As it would be written in C.
    pub fn name(&self, id: TypeId) -> String {
        self.name_to_depth(id, 16)
    }

    fn name_to_depth(&self, id: TypeId, depth: u32) -> String {
        let ty = &self.0[id];
        if let Some(name) = &ty.name {
            return name.clone();
        }
        if depth == 0 {
            return "...".into();
        }
        match &ty.kind {
            Kind::Alias(target) => self.name_to_depth(*target, depth - 1),
            Kind::Pointer(target) => match self.kind(*target) {
                Kind::Function => "function pointer".into(),
                _ => format!("{} *", self.name_to_depth(*target, depth - 1)),
            },
            Kind::Array { element, count } => {
                // The outer dimension comes first: `int[2][3]`.
                let element = self.name_to_depth(*element, depth - 1);
                match element.split_once('[') {
                    Some((name, rest)) => format!("{name}[{count}][{rest}"),
                    None => format!("{element}[{count}]"),
                }
            }
            Kind::Struct(_) | Kind::Declaration => "struct".into(),
            Kind::Enum { .. } => "enum".into(),
            Kind::Function => "function".into(),
            _ => "void".into(),
        }
    }

    /// Compilers count the bits from the start of the structure. Reading needs
    /// them from the start of a number of the right size.
    pub fn place_bit_fields(&mut self) {
        for id in 0..self.0.len() {
            let Kind::Struct(mut members) = self.0[id].kind.clone() else {
                continue;
            };
            for member in &mut members {
                let unit = self.size(member.ty) * 8;
                if let Some((first, width)) = member.bits
                    && unit > 0
                {
                    let bit = member.offset * 8 + first;
                    member.offset = bit / unit * (unit / 8);
                    member.bits = Some((bit % unit, width));
                }
            }
            self.0[id].kind = Kind::Struct(members);
        }
    }

    /// Replaces declarations by the definition with the same name.
    pub fn connect_declarations(&mut self) {
        let mut definitions = std::collections::HashMap::new();
        for (id, ty) in self.0.iter().enumerate() {
            if let (Kind::Struct(_) | Kind::Enum { .. }, Some(name)) = (&ty.kind, &ty.name) {
                definitions.entry(name.clone()).or_insert(id);
            }
        }
        for ty in &mut self.0 {
            if ty.kind == Kind::Declaration
                && let Some(id) = ty.name.as_ref().and_then(|name| definitions.get(name))
            {
                ty.kind = Kind::Alias(*id);
            }
        }
    }
}
