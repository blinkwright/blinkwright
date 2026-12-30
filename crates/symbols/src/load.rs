//! Reads an ELF file with DWARF debug information into [`Program`].

use std::{borrow::Cow, collections::HashMap, ops::Range, path::PathBuf};

use gimli::{
    AttributeValue, DebugInfoOffset, DebuggingInformationEntry, DwAt, EndianSlice, EntriesTreeNode,
    LittleEndian, Operation, Reader as _, UnitOffset, UnitSectionOffset, constants as dw,
};
use object::{
    Object, ObjectSection, ObjectSymbol, SectionFlags, SymbolKind, SymbolSection,
    read::elf::ProgramHeader as _,
};

use crate::{
    Architecture, Error, Function, Inlined, Local, Location, Program, Result, Storage, Variable,
    lines::Row,
    types::{Kind, Member, Type, TypeId},
};

type Slice<'a> = EndianSlice<'a, LittleEndian>;
type Entry<'a> = DebuggingInformationEntry<Slice<'a>>;
type Dwarf<'a> = gimli::Dwarf<Slice<'a>>;
type Unit<'a> = gimli::Unit<Slice<'a>>;

fn dwarf_error(error: gimli::Error) -> Error {
    Error(format!("damaged debug information: {error}"))
}

impl Program {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let elf = object::File::parse(data).map_err(|e| Error(e.to_string()))?;
        let architecture = match elf.architecture() {
            object::Architecture::Arm => Architecture::Arm,
            object::Architecture::Riscv32 => Architecture::RiscV,
            object::Architecture::Xtensa => Architecture::Xtensa,
            _ => return Err(Error("this is not a program for a microcontroller".into())),
        };
        let is_arm = architecture == Architecture::Arm;
        let mut program = Self {
            architecture,
            // The lowest bit only says that it is Thumb code.
            entry: elf.entry() as u32 & if is_arm { !1 } else { !0 },
            ..Self::default()
        };
        for symbol in elf.symbols() {
            // Names of source files have no place in the program.
            if symbol.is_undefined() || symbol.kind() == SymbolKind::File {
                continue;
            }
            if let Ok(name) = symbol.name()
                && !name.is_empty()
                && !name.starts_with('$')
            {
                // The lowest bit of a function only says that it is Thumb code.
                let mask = if is_arm && symbol.kind() == SymbolKind::Text {
                    !1
                } else {
                    !0
                };
                if symbol.section() == SymbolSection::Absolute {
                    program.constants.insert(name.to_owned());
                }
                let section = symbol.section_index();
                let section = section.and_then(|index| elf.section_by_index(index).ok());
                if section.is_some_and(|section| !has_code(&section)) {
                    program.names_no_code.insert(name.to_owned());
                }
                program
                    .symbols
                    .insert(name.to_owned(), symbol.address() as u32 & mask);
            }
        }
        let copied = copied_variables(&elf);
        for section in elf.sections() {
            let SectionFlags::Elf { sh_flags, .. } = section.flags() else {
                continue;
            };
            let start = section.address() as u32;
            // The Pico SDK puts functions among the variables, and the linker
            // then calls all of them code.
            let mixed = copied.iter().any(|range| range.contains(&start));
            let writable = mixed || sh_flags.0 & object::elf::SHF_WRITE.0 != 0;
            let loaded = sh_flags.0 & object::elf::SHF_ALLOC.0 != 0;
            let name = section.name().unwrap_or_default();
            let reserved = name.contains("stack") || name.contains("heap");
            if loaded && writable && !reserved && section.size() > 0 {
                let range = start..start + section.size() as u32;
                if sh_flags.0 & object::elf::SHF_EXECINSTR.0 != 0 {
                    program.functions_in_data.push(range.clone());
                }
                program.data.push(range);
            }
            if loaded
                && !writable
                && let Ok(content) = section.data()
                && !content.is_empty()
            {
                program.sections.push((start, content.to_vec()));
            }
        }

        let section = |name: &str| -> std::result::Result<Cow<'_, [u8]>, gimli::Error> {
            let section = elf.section_by_name(name);
            Ok(section
                .and_then(|s| s.uncompressed_data().ok())
                .unwrap_or_default())
        };
        let sections = gimli::DwarfSections::load(|id| section(id.name())).map_err(dwarf_error)?;
        program.frames = section(".debug_frame").map_err(dwarf_error)?.into_owned();
        let dwarf = sections.borrow(|data| EndianSlice::new(data, LittleEndian));

        let mut loader = Loader {
            dwarf: &dwarf,
            program: &mut program,
            files: HashMap::new(),
            type_ids: HashMap::new(),
        };
        let mut headers = dwarf.units();
        while let Some(header) = headers.next().map_err(dwarf_error)? {
            let unit = dwarf.unit(header).map_err(dwarf_error)?;
            loader.unit(&unit).map_err(dwarf_error)?;
        }
        program.finish();
        Ok(program)
    }

    fn finish(&mut self) {
        self.add_basic_types();
        self.types.connect_declarations();
        self.types.place_bit_fields();
        // At one address, the end of a range comes before the next start.
        self.rows.sort_by_key(|row| (row.address, !row.end));
        self.functions.sort_by_key(|f| f.range.start);
        self.functions.dedup_by_key(|f| f.range.start);
        for (index, variable) in self.statics.iter().enumerate() {
            self.static_names
                .entry(variable.name.clone())
                .or_insert(index);
        }
    }
}

fn has_code<'d>(section: &impl ObjectSection<'d>) -> bool {
    match section.flags() {
        SectionFlags::Elf { sh_flags, .. } => {
            section.size() > 0 && sh_flags.0 & object::elf::SHF_EXECINSTR.0 != 0
        }
        _ => true,
    }
}

/// The memory that the start of the program fills from the flash, and that the
/// program changes later.
fn copied_variables(elf: &object::File<'_>) -> Vec<Range<u32>> {
    let object::File::Elf32(elf) = elf else {
        return Vec::new();
    };
    let endian = elf.endian();
    let headers = elf.elf_program_headers().iter();
    let copied = headers.filter(|header| {
        header.p_type(endian) == object::elf::PT_LOAD
            && header.p_flags(endian).0 & object::elf::PF_W.0 != 0
            && header.p_vaddr(endian) != header.p_paddr(endian)
    });
    let range = |start: u32, length: u32| start..start.saturating_add(length);
    copied
        .map(|header| range(header.p_vaddr(endian), header.p_memsz(endian)))
        .collect()
}

struct Loader<'a, 'p> {
    dwarf: &'a Dwarf<'a>,
    program: &'p mut Program,
    files: HashMap<PathBuf, usize>,
    type_ids: HashMap<UnitSectionOffset, TypeId>,
}

/// Where in the tree an entry is.
#[derive(Clone, Copy, Default)]
struct Scope<'s> {
    function: Option<usize>,
    inlined: Option<usize>,
    ranges: &'s [Range<u32>],
    namespace: &'s str,
}

impl<'a> Loader<'a, '_> {
    fn unit(&mut self, unit: &Unit<'a>) -> gimli::Result<()> {
        let files = self.lines(unit)?;
        let mut tree = unit.entries_tree(None)?;
        let root = tree.root()?;
        let mut children = root.children();
        while let Some(child) = children.next()? {
            self.entry(unit, &files, child, Scope::default())?;
        }
        Ok(())
    }

    /// Reads the line table, and returns the number in `program.files` of each
    /// file of the unit.
    fn lines(&mut self, unit: &Unit<'a>) -> gimli::Result<Vec<usize>> {
        let Some(lines) = unit.line_program.clone() else {
            return Ok(Vec::new());
        };
        let header = lines.header();
        let folder = unit
            .comp_dir
            .map(|dir| PathBuf::from(dir.to_string_lossy().as_ref()))
            .unwrap_or_default();
        let mut files = Vec::new();
        // Before version 5, the first file has number 1.
        if header.version() < 5 {
            files.push(0);
        }
        for file in header.file_names() {
            let mut path = folder.clone();
            if let Some(directory) = file.directory(header) {
                let directory = self.dwarf.attr_string(unit, directory)?;
                path.push(directory.to_string_lossy().as_ref());
            }
            let name = self.dwarf.attr_string(unit, file.path_name())?;
            path.push(name.to_string_lossy().as_ref());
            files.push(self.file(normal(&path)));
        }
        let mut rows = lines.rows();
        // Removed functions keep their lines, at address 0.
        let mut removed = true;
        let mut start = true;
        while let Some((_, row)) = rows.next_row()? {
            let address = row.address() as u32;
            if start {
                removed = address == 0;
            }
            start = row.end_sequence();
            if !removed {
                self.program.rows.push(Row {
                    address,
                    file: files.get(row.file_index() as usize).copied().unwrap_or(0),
                    line: row.line().map_or(0, |line| line.get() as u32),
                    statement: row.is_stmt(),
                    end: row.end_sequence(),
                });
            }
        }
        Ok(files)
    }

    fn file(&mut self, path: PathBuf) -> usize {
        if let Some(index) = self.files.get(&path) {
            return *index;
        }
        let index = self.program.files.len();
        self.program.files.push(path.clone());
        self.files.insert(path, index);
        index
    }

    fn entry(
        &mut self,
        unit: &Unit<'a>,
        files: &[usize],
        node: EntriesTreeNode<'_, '_, Slice<'a>>,
        scope: Scope<'_>,
    ) -> gimli::Result<()> {
        let entry = node.entry();
        let mut inner = scope;
        let ranges;
        let namespace;
        match entry.tag() {
            dw::DW_TAG_subprogram => {
                ranges = self.ranges(unit, entry)?;
                let Some(range) = ranges.first().cloned() else {
                    // Only a declaration, or the model of an inlined function.
                    return Ok(());
                };
                self.program.functions.push(Function {
                    name: self.name(unit, entry)?.unwrap_or_default(),
                    range,
                    frame_base: expression(entry, dw::DW_AT_frame_base),
                    variables: Vec::new(),
                    inlined: Vec::new(),
                });
                inner.function = Some(self.program.functions.len() - 1);
                inner.inlined = None;
                inner.ranges = &[];
            }
            dw::DW_TAG_inlined_subroutine => {
                let Some(function) = scope.function else {
                    return Ok(());
                };
                ranges = self.ranges(unit, entry)?;
                let line = number(entry, dw::DW_AT_call_line);
                let file = match entry.attr_value(dw::DW_AT_call_file) {
                    Some(AttributeValue::FileIndex(index)) => files.get(index as usize),
                    _ => None,
                };
                let call = line.zip(file).map(|(line, file)| Location {
                    file: self.program.files[*file].clone(),
                    line: line as u32,
                });
                let name = self.name(unit, entry)?.unwrap_or_default();
                let inlined = &mut self.program.functions[function].inlined;
                inlined.push(Inlined {
                    name,
                    ranges: ranges.clone(),
                    call,
                });
                inner.inlined = Some(inlined.len() - 1);
                inner.ranges = &ranges;
            }
            dw::DW_TAG_lexical_block => {
                ranges = self.ranges(unit, entry)?;
                if !ranges.is_empty() {
                    inner.ranges = &ranges;
                }
            }
            dw::DW_TAG_namespace => {
                let name = self.name(unit, entry)?.unwrap_or_default();
                namespace = format!("{}{name}::", scope.namespace);
                inner.namespace = &namespace;
            }
            dw::DW_TAG_variable | dw::DW_TAG_formal_parameter => {
                self.variable(unit, entry, scope)?;
                return Ok(());
            }
            _ => {
                if self.is_type(entry.tag()) {
                    self.define_type(unit, node)?;
                }
                return Ok(());
            }
        }
        let mut children = node.children();
        while let Some(child) = children.next()? {
            self.entry(unit, files, child, inner)?;
        }
        Ok(())
    }

    fn variable(
        &mut self,
        unit: &Unit<'a>,
        entry: &Entry<'a>,
        scope: Scope<'_>,
    ) -> gimli::Result<()> {
        // The place of an external variable is given with its definition.
        if entry.has_attr(dw::DW_AT_declaration) {
            return Ok(());
        }
        let Some(name) = self.name(unit, entry)? else {
            return Ok(());
        };
        let ty = self.type_of(unit, entry)?;
        let storage = self.storage(unit, entry)?;
        match (&storage, scope.function) {
            (Storage::Static(address), function) => {
                if *address == 0 {
                    return Ok(());
                }
                let local = Variable { name, ty, storage };
                // Static variables of functions are visible everywhere, because
                // they can be watched at any time.
                self.program.statics.push(Variable {
                    name: format!("{}{}", scope.namespace, local.name),
                    ..local.clone()
                });
                if let Some(function) = function {
                    self.local(function, local, scope);
                }
            }
            (_, Some(function)) => {
                self.local(function, Variable { name, ty, storage }, scope);
            }
            _ => {}
        }
        Ok(())
    }

    fn local(&mut self, function: usize, variable: Variable, scope: Scope<'_>) {
        self.program.functions[function].variables.push(Local {
            variable,
            scope: scope.ranges.to_vec(),
            owner: scope.inlined,
        });
    }

    fn storage(&self, unit: &Unit<'a>, entry: &Entry<'a>) -> gimli::Result<Storage> {
        if let Some(value) = entry.attr_value(dw::DW_AT_const_value) {
            return Ok(match value {
                AttributeValue::Block(data) => Storage::Constant(data.slice().to_vec()),
                other => {
                    let value = other
                        .sdata_value()
                        .or_else(|| other.udata_value().map(|v| v as i64));
                    value.map_or(Storage::Missing, |v| {
                        Storage::Constant(v.to_le_bytes().to_vec())
                    })
                }
            });
        }
        let Some(value) = entry.attr_value(dw::DW_AT_location) else {
            return Ok(Storage::Missing);
        };
        if let AttributeValue::Exprloc(expression) = &value {
            let bytes = self.direct(unit, expression.0)?;
            if let Some(address) = fixed_address(&bytes) {
                return Ok(Storage::Static(address));
            }
            return Ok(Storage::Expression(bytes));
        }
        let Some(mut list) = self.dwarf.attr_locations(unit, value)? else {
            return Ok(Storage::Missing);
        };
        let mut parts = Vec::new();
        while let Some(part) = list.next()? {
            let range = part.range.begin as u32..part.range.end as u32;
            parts.push((range, self.direct(unit, part.data.0)?));
        }
        Ok(Storage::List(parts))
    }

    /// Clang keeps addresses in a table of their own, and an expression has only
    /// their number. This puts the addresses back.
    fn direct(&self, unit: &Unit<'a>, bytes: Slice<'a>) -> gimli::Result<Vec<u8>> {
        let mut result = Vec::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            let before = rest;
            let (code, index) = match Operation::parse(&mut rest, unit.encoding()) {
                Ok(Operation::AddressIndex { index }) => (dw::DW_OP_addr, index),
                Ok(Operation::ConstantIndex { index }) => (dw::DW_OP_const4u, index),
                // A jump counts bytes, whose number would change.
                Ok(Operation::Bra { .. } | Operation::Skip { .. }) | Err(_) => {
                    return Ok(bytes.slice().to_vec());
                }
                Ok(_) => {
                    let size = before.len() - rest.len();
                    result.extend_from_slice(&before.slice()[..size]);
                    continue;
                }
            };
            let address = self.dwarf.address(unit, index)? as u32;
            result.push(code.0);
            result.extend_from_slice(&address.to_le_bytes());
        }
        Ok(result)
    }

    fn ranges(&self, unit: &Unit<'a>, entry: &Entry<'a>) -> gimli::Result<Vec<Range<u32>>> {
        let mut ranges = Vec::new();
        let mut list = self.dwarf.die_ranges(unit, entry)?;
        while let Some(range) = list.next()? {
            // Functions that the linker removed have address 0.
            if range.begin != 0 && range.end > range.begin {
                ranges.push(range.begin as u32..range.end as u32);
            }
        }
        Ok(ranges)
    }

    /// The name can be at the entry where the function or variable is declared.
    fn name(&self, unit: &Unit<'a>, entry: &Entry<'a>) -> gimli::Result<Option<String>> {
        if let Some(name) = entry.attr_value(dw::DW_AT_name) {
            let name = self.dwarf.attr_string(unit, name)?;
            return Ok(Some(name.to_string_lossy().into_owned()));
        }
        self.origin(unit, entry, |loader, unit, entry| loader.name(unit, entry))
    }

    fn type_of(&mut self, unit: &Unit<'a>, entry: &Entry<'a>) -> gimli::Result<TypeId> {
        let found = self.type_attribute(unit, entry)?;
        Ok(match found {
            Some(offset) => self.type_id(offset),
            None => self.void(),
        })
    }

    fn type_attribute(
        &self,
        unit: &Unit<'a>,
        entry: &Entry<'a>,
    ) -> gimli::Result<Option<UnitSectionOffset>> {
        if let Some(value) = entry.attr_value(dw::DW_AT_type) {
            return Ok(reference(unit, &value));
        }
        self.origin(unit, entry, |loader, unit, entry| {
            loader.type_attribute(unit, entry)
        })
    }

    fn origin<T>(
        &self,
        unit: &Unit<'a>,
        entry: &Entry<'a>,
        read: impl Fn(&Self, &Unit<'a>, &Entry<'a>) -> gimli::Result<Option<T>>,
    ) -> gimli::Result<Option<T>> {
        for attribute in [dw::DW_AT_abstract_origin, dw::DW_AT_specification] {
            match entry.attr_value(attribute) {
                Some(AttributeValue::UnitRef(offset)) => {
                    return read(self, unit, &unit.entry(offset)?);
                }
                // With link-time optimisation it can be in another unit.
                Some(AttributeValue::DebugInfoRef(offset)) => {
                    let Some((other, offset)) = self.other_unit(offset)? else {
                        return Ok(None);
                    };
                    return read(self, &other, &other.entry(offset)?);
                }
                _ => {}
            }
        }
        Ok(None)
    }

    fn other_unit(&self, offset: DebugInfoOffset) -> gimli::Result<Option<(Unit<'a>, UnitOffset)>> {
        let mut headers = self.dwarf.units();
        while let Some(header) = headers.next()? {
            if let Some(offset) = offset.to_unit_offset(&header) {
                return Ok(Some((self.dwarf.unit(header)?, offset)));
            }
        }
        Ok(None)
    }

    fn void(&mut self) -> TypeId {
        let types = &mut self.program.types.0;
        if types.is_empty() {
            types.push(VOID);
        }
        0
    }

    /// Reserves a number when a type is used before it is defined.
    fn type_id(&mut self, offset: UnitSectionOffset) -> TypeId {
        self.void();
        let types = &mut self.program.types.0;
        *self.type_ids.entry(offset).or_insert_with(|| {
            types.push(VOID);
            types.len() - 1
        })
    }

    fn is_type(&self, tag: gimli::DwTag) -> bool {
        matches!(
            tag,
            dw::DW_TAG_base_type
                | dw::DW_TAG_typedef
                | dw::DW_TAG_const_type
                | dw::DW_TAG_volatile_type
                | dw::DW_TAG_restrict_type
                | dw::DW_TAG_atomic_type
                | dw::DW_TAG_pointer_type
                | dw::DW_TAG_reference_type
                | dw::DW_TAG_rvalue_reference_type
                | dw::DW_TAG_array_type
                | dw::DW_TAG_structure_type
                | dw::DW_TAG_class_type
                | dw::DW_TAG_union_type
                | dw::DW_TAG_enumeration_type
                | dw::DW_TAG_subroutine_type
        )
    }

    fn define_type(
        &mut self,
        unit: &Unit<'a>,
        node: EntriesTreeNode<'_, '_, Slice<'a>>,
    ) -> gimli::Result<()> {
        let entry = node.entry();
        let id = self.type_id(entry.offset().to_unit_section_offset(unit));
        let name = match entry.attr_value(dw::DW_AT_name) {
            Some(name) => {
                let name = self.dwarf.attr_string(unit, name)?;
                Some(name.to_string_lossy().into_owned())
            }
            None => None,
        };
        let mut size = number(entry, dw::DW_AT_byte_size).unwrap_or(0) as u32;
        let declaration = entry.has_attr(dw::DW_AT_declaration);
        let kind = match entry.tag() {
            dw::DW_TAG_base_type => match entry.attr_value(dw::DW_AT_encoding) {
                Some(AttributeValue::Encoding(encoding)) => match encoding {
                    dw::DW_ATE_boolean => Kind::Bool,
                    dw::DW_ATE_float => Kind::Float,
                    dw::DW_ATE_signed => Kind::Signed,
                    dw::DW_ATE_signed_char | dw::DW_ATE_unsigned_char => {
                        // `uint8_t` is a number, `char` is a character.
                        match (name.as_deref(), encoding) {
                            (Some("char"), _) => Kind::Char,
                            (_, dw::DW_ATE_signed_char) => Kind::Signed,
                            _ => Kind::Unsigned,
                        }
                    }
                    _ => Kind::Unsigned,
                },
                _ => Kind::Unsigned,
            },
            dw::DW_TAG_pointer_type
            | dw::DW_TAG_reference_type
            | dw::DW_TAG_rvalue_reference_type => {
                size = 4;
                Kind::Pointer(self.type_of(unit, entry)?)
            }
            dw::DW_TAG_structure_type
            | dw::DW_TAG_class_type
            | dw::DW_TAG_union_type
            | dw::DW_TAG_enumeration_type
                if declaration =>
            {
                Kind::Declaration
            }
            dw::DW_TAG_subroutine_type => Kind::Function,
            dw::DW_TAG_array_type => {
                let element = self.type_of(unit, entry)?;
                let mut counts = Vec::new();
                let mut children = node.children();
                while let Some(child) = children.next()? {
                    let child = child.entry();
                    if child.tag() == dw::DW_TAG_subrange_type {
                        let count = number(child, dw::DW_AT_count).or_else(|| {
                            // Arrays without a length have an upper bound of -1.
                            let last = number(child, dw::DW_AT_upper_bound)?;
                            Some((last as u32).wrapping_add(1).into())
                        });
                        counts.push(count.unwrap_or(0) as u32);
                    }
                }
                self.array(id, element, &counts);
                return Ok(());
            }
            dw::DW_TAG_structure_type | dw::DW_TAG_class_type | dw::DW_TAG_union_type => {
                let mut members = Vec::new();
                let mut children = node.children();
                while let Some(child) = children.next()? {
                    let tag = child.entry().tag();
                    if tag == dw::DW_TAG_member || tag == dw::DW_TAG_inheritance {
                        members.extend(self.member(unit, child.entry())?);
                    } else if self.is_type(tag) {
                        self.define_type(unit, child)?;
                    }
                }
                Kind::Struct(members)
            }
            dw::DW_TAG_enumeration_type => {
                let mut values = Vec::new();
                let mut children = node.children();
                while let Some(child) = children.next()? {
                    let child = child.entry();
                    if let (Some(name), Some(value)) = (
                        self.name(unit, child)?,
                        child.attr_value(dw::DW_AT_const_value),
                    ) {
                        let value = value
                            .sdata_value()
                            .or_else(|| value.udata_value().map(|v| v as i64));
                        values.push((name, value.unwrap_or(0)));
                    }
                }
                let signed = values.iter().any(|(_, value)| *value < 0);
                Kind::Enum { values, signed }
            }
            _ => Kind::Alias(self.type_of(unit, entry)?),
        };
        self.program.types.0[id] = Type { name, kind, size };
        Ok(())
    }

    /// `int a[2][3]` becomes an array of two arrays of three.
    fn array(&mut self, id: TypeId, element: TypeId, counts: &[u32]) {
        let array = |element, count| Type {
            name: None,
            kind: Kind::Array { element, count },
            size: 0,
        };
        let (first, rest) = counts.split_first().unwrap_or((&0, &[]));
        let mut element = element;
        for count in rest.iter().rev() {
            self.program.types.0.push(array(element, *count));
            element = self.program.types.0.len() - 1;
        }
        self.program.types.0[id] = array(element, *first);
    }

    fn member(&mut self, unit: &Unit<'a>, entry: &Entry<'a>) -> gimli::Result<Option<Member>> {
        // Static members of C++ classes are not inside the object.
        if entry.has_attr(dw::DW_AT_external) {
            return Ok(None);
        }
        let name = self.name(unit, entry)?.unwrap_or_default();
        let ty = self.type_of(unit, entry)?;
        let offset = number(entry, dw::DW_AT_data_member_location).unwrap_or(0) as u32;
        let size = number(entry, dw::DW_AT_bit_size).map(|size| size as u32);
        let bits = size.map(|size| {
            let first = number(entry, dw::DW_AT_data_bit_offset).map(|bit| bit as u32);
            // Older compilers count from the highest bit of the storage unit.
            let first = first.unwrap_or_else(|| {
                let unit = number(entry, dw::DW_AT_byte_size).unwrap_or(4) as u32 * 8;
                let from_top = number(entry, dw::DW_AT_bit_offset).unwrap_or(0) as u32;
                unit.saturating_sub(from_top + size)
            });
            (first, size)
        });
        Ok(Some(Member {
            name,
            ty,
            offset,
            bits,
        }))
    }
}

const VOID: Type = Type {
    name: None,
    kind: Kind::Void,
    size: 0,
};

fn number(entry: &Entry<'_>, attribute: DwAt) -> Option<u64> {
    entry.attr_value(attribute)?.udata_value()
}

fn expression(entry: &Entry<'_>, attribute: DwAt) -> Option<Vec<u8>> {
    match entry.attr_value(attribute)? {
        AttributeValue::Exprloc(expression) => Some(expression.0.slice().to_vec()),
        _ => None,
    }
}

/// An expression that is nothing but an address, or a place after one. Clang
/// puts small variables together and counts from the first.
fn fixed_address(bytes: &[u8]) -> Option<u32> {
    let (code, rest) = bytes.split_first()?;
    let (address, rest) = rest.split_first_chunk::<4>()?;
    if *code != dw::DW_OP_addr.0 {
        return None;
    }
    let address = u32::from_le_bytes(*address);
    let offset = match rest.split_first() {
        None => 0,
        Some((code, rest)) if *code == dw::DW_OP_plus_uconst.0 => {
            let mut rest = EndianSlice::new(rest, LittleEndian);
            let offset = rest.read_uleb128().ok()?;
            u32::try_from(offset).ok().filter(|_| rest.is_empty())?
        }
        Some(_) => return None,
    };
    // Without a place, the linker has removed it.
    match address {
        0 => Some(0),
        _ => address.checked_add(offset),
    }
}

fn reference(unit: &Unit<'_>, value: &AttributeValue<Slice<'_>>) -> Option<UnitSectionOffset> {
    match value {
        AttributeValue::UnitRef(offset) => Some(offset.to_unit_section_offset(unit)),
        AttributeValue::DebugInfoRef(offset) => Some(UnitSectionOffset(offset.0)),
        _ => None,
    }
}

/// Removes `.` and `..` without looking at the disk.
fn normal(path: &std::path::Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                normal.pop();
            }
            std::path::Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}
