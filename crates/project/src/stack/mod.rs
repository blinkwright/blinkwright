//! How much stack a program can need, without running it.
//!
//! The machine code is followed from the start of each function. This needs no
//! option of the compiler and works for libraries too. What a pointer calls
//! and how often a function calls itself is not in the code, so such a result
//! is a lower limit and says why.

mod riscv;
mod thumb;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use object::{
    Architecture, Object as _, ObjectSection as _, ObjectSymbol as _, SectionFlags, SymbolKind, elf,
};
use serde::Serialize;
use thumb::Step;

/// Functions that call each other in circles have very many paths.
const MOST_STEPS: usize = 20_000;
/// The vector table of the largest chips: 16 exceptions and 496 interrupts.
const MOST_VECTORS: usize = 512;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub program: PathBuf,
    /// What the linker script keeps for the stack, if it says so.
    pub reserved: Option<u64>,
    /// Bytes that the core itself saves for each interrupt. A RISC-V core saves none.
    pub interrupt_frame: u64,
    /// Where a stack begins, the deepest first.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Start,
    Interrupt,
    /// Nothing calls it directly: a task, a callback or an unused function.
    Pointer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// A function is called through a pointer.
    Pointer,
    Recursion,
    /// An array or `alloca` with a size that is known only at run time.
    Dynamic,
    /// Code that is not in the program or has no name, such as the ROM.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub bytes: u64,
    /// Why it can be more than `bytes`. Empty if it cannot.
    pub at_least: BTreeSet<Limit>,
    /// The deepest path, from the entry down.
    pub path: Vec<Call>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Call {
    pub function: String,
    /// In use by this function when it calls the next one, or at most.
    pub bytes: u64,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start of the program",
            Self::Interrupt => "Interrupt",
            Self::Pointer => "Task, callback or unused",
        }
    }
}

impl Limit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pointer => "calls through a pointer",
            Self::Recursion => "calls itself",
            Self::Dynamic => "has arrays of variable size",
            Self::Unknown => "calls code without a name, such as the ROM of the chip",
        }
    }
}

impl Entry {
    /// Such as `312 B`, or `312 B +` if it can be more.
    pub fn size(&self) -> String {
        let more = if self.at_least.is_empty() { "" } else { " +" };
        format!("{}{more}", crate::size::bytes(self.bytes))
    }

    /// Such as `calls through a pointer, calls itself`.
    pub fn reasons(&self) -> String {
        let labels: Vec<_> = self.at_least.iter().map(|limit| limit.label()).collect();
        labels.join(", ")
    }
}

impl Report {
    pub fn start(&self) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.kind == Kind::Start)
    }

    /// What an interrupt needs besides its own functions, as a sentence.
    pub fn frame_text(&self) -> String {
        match self.interrupt_frame {
            0 => "The bytes that an interrupt saves are part of its function.".into(),
            frame => format!(
                "Each interrupt also needs {} that the core saves.",
                crate::size::bytes(frame)
            ),
        }
    }

    /// The interrupt that needs most. Others can come on top, if their
    /// priority is higher.
    pub fn deepest_interrupt(&self) -> Option<&Entry> {
        let mut interrupts = self.entries.iter();
        interrupts.find(|entry| entry.kind == Kind::Interrupt)
    }
}

/// The report of the program that the project builds.
pub fn for_project(folder: &Path) -> Result<Report, String> {
    let project = crate::Project::load(folder).map_err(|e| storage::explain(&e))?;
    let program = crate::resolve_program(folder, &project)?
        .filter(|program| program.is_file())
        .ok_or("No built program found. Build the project first.")?;
    read(&program)
}

pub fn read(program: &Path) -> Result<Report, String> {
    let data = fs::read(program).map_err(|error| {
        format!(
            "Cannot read {}. {}",
            program.display(),
            storage::explain(&error)
        )
    })?;
    let mut report = analyze(&data)?;
    report.program = program.to_owned();
    Ok(report)
}

/// The machine code and constants of the program.
struct Memory<'a>(Vec<(u32, &'a [u8])>);

impl<'a> Memory<'a> {
    fn at(&self, address: u32) -> Option<&'a [u8]> {
        self.0.iter().find_map(|(start, data)| {
            let offset = address.checked_sub(*start)? as usize;
            data.get(offset..).filter(|data| !data.is_empty())
        })
    }

    fn word(&self, address: u32) -> Option<u32> {
        let bytes = self.at(address)?.get(..4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }
}

#[derive(Default)]
struct Function {
    name: String,
    end: u32,
    /// The most that it uses itself.
    own: u32,
    /// How much it uses at each call, and what it calls.
    calls: Vec<(u32, u32)>,
    limits: BTreeSet<Limit>,
    floating: bool,
    /// Ends as an interrupt does. Only a RISC-V core shows this.
    interrupt: bool,
    /// Helpers that save its registers. Their stack counts as its own.
    savers: BTreeSet<u32>,
}

/// What each function can need, together with those that it calls.
pub struct Needs {
    /// The end of the function, its bytes, and whether it can be more.
    functions: BTreeMap<u32, (u32, u64, bool)>,
    /// Bytes that the core itself saves for each interrupt.
    pub interrupt_frame: u64,
}

impl Needs {
    pub fn read(data: &[u8]) -> Result<Self, String> {
        let code = Code::read(data)?;
        let mut search = Search::new(&code.functions);
        let functions = code.functions.iter().map(|(address, function)| {
            let worst = search.worst(*address, &mut Vec::new());
            let is_more = !worst.limits.is_empty();
            (*address, (function.end, worst.bytes, is_more))
        });
        Ok(Self {
            functions: functions.collect(),
            interrupt_frame: code.interrupt_frame,
        })
    }

    /// Bytes of the function at this address, and whether it can be more.
    pub fn at(&self, address: u32) -> Option<(u64, bool)> {
        let (_, (end, bytes, is_more)) = self.functions.range(..=address).next_back()?;
        (address < *end).then_some((*bytes, *is_more))
    }
}

/// All functions of a program, with what each one uses itself.
struct Code {
    functions: BTreeMap<u32, Function>,
    starts: Vec<(u32, Kind)>,
    reserved: Option<u64>,
    interrupt_frame: u64,
}

impl Code {
    fn read(data: &[u8]) -> Result<Self, String> {
        let file = object::File::parse(data).map_err(|_| "Choose an ELF program.")?;
        let is_arm = match file.architecture() {
            Architecture::Arm => true,
            Architecture::Riscv32 => false,
            _ => {
                return Err(
                "The stack by call path can read programs for Arm Cortex-M and for RISC-V with \
                 32 bits only."
                    .into(),
            );
            }
        };
        let mut memory = Memory(Vec::new());
        for section in file.sections() {
            let SectionFlags::Elf { sh_flags, .. } = section.flags() else {
                continue;
            };
            let content = section.data().unwrap_or_default();
            if sh_flags.0 & elf::SHF_ALLOC.0 != 0 && !content.is_empty() {
                memory.0.push((section.address() as u32, content));
            }
        }
        memory.0.sort_by_key(|(address, _)| *address);
        let (mut functions, constants) = symbols(&file, is_arm);
        if functions.is_empty() {
            return Err(
                "The program has no function names. Build it without stripping them.".into(),
            );
        }
        let starts: HashSet<u32> = functions.keys().copied().collect();
        let entry_points = if is_arm {
            follow_thumb(&memory, &constants, &starts, &mut functions);
            vectors(&memory, &functions)
        } else {
            let walk = riscv_walk(&file, &memory, &constants, &starts)?;
            for (start, function) in &mut functions {
                walk.follow(*start, function);
            }
            riscv_starts(&file, &functions)
        };
        let floating = functions.values().any(|function| function.floating);
        Ok(Self {
            functions,
            starts: entry_points,
            reserved: reserved(&file),
            interrupt_frame: match (is_arm, floating) {
                (false, _) => 0,
                (true, true) => 104,
                (true, false) => 32,
            },
        })
    }
}

fn analyze(data: &[u8]) -> Result<Report, String> {
    let code = Code::read(data)?;
    Ok(Report {
        program: PathBuf::new(),
        reserved: code.reserved,
        interrupt_frame: code.interrupt_frame,
        entries: entries(&code.functions, &code.starts),
    })
}

fn follow_thumb(
    memory: &Memory,
    constants: &BTreeMap<u32, bool>,
    starts: &HashSet<u32>,
    functions: &mut BTreeMap<u32, Function>,
) {
    let cases: HashSet<u32> = functions
        .iter()
        .filter(|(_, function)| function.name.starts_with("__gnu_thumb1_case"))
        .map(|(address, _)| *address)
        .collect();
    let walk = Walk {
        memory,
        constants,
        starts,
        cases: &cases,
    };
    for (start, function) in functions {
        walk.follow(*start, function);
    }
}

fn riscv_walk<'a>(
    file: &object::File,
    memory: &'a Memory<'a>,
    constants: &'a BTreeMap<u32, bool>,
    starts: &'a HashSet<u32>,
) -> Result<riscv::Walk<'a>, String> {
    // The compiler lists the extensions of the core here, as text.
    let attributes = file.section_by_name(".riscv.attributes");
    let attributes = attributes.and_then(|section| section.data().ok());
    let has = |name: &[u8]| attributes.is_some_and(|text| text.windows(4).any(|w| w == name));
    if has(b"zcmt") {
        return Err(
            "The stack by call path cannot follow the table jumps (Zcmt) of this \
                    program. Build it without this extension."
                .into(),
        );
    }
    let mut symbols = file.symbols();
    let global_pointer = symbols.find(|symbol| symbol.name() == Ok("__global_pointer$"));
    Ok(riscv::Walk {
        memory,
        constants,
        starts,
        global_pointer: global_pointer.map(|symbol| symbol.address() as u32),
        has_push: has(b"zcmp"),
    })
}

/// The program names its start. There is no table of interrupts that all
/// chips share, but their functions end in a way of their own.
fn riscv_starts(file: &object::File, functions: &BTreeMap<u32, Function>) -> Vec<(u32, Kind)> {
    let start = Some(file.entry() as u32).filter(|entry| functions.contains_key(entry));
    let interrupts = functions
        .iter()
        .filter(|(address, function)| function.interrupt && Some(**address) != start)
        .map(|(address, _)| (*address, Kind::Interrupt));
    let start = start.map(|address| (address, Kind::Start));
    start.into_iter().chain(interrupts).collect()
}

/// Functions by address, and the places in the code that hold constants.
fn symbols(file: &object::File, is_arm: bool) -> (BTreeMap<u32, Function>, BTreeMap<u32, bool>) {
    let mut functions: BTreeMap<u32, Function> = BTreeMap::new();
    let mut constants = BTreeMap::new();
    let mut ends = BTreeMap::new();
    for section in file.sections() {
        ends.insert(section.address(), section.address() + section.size());
    }
    for symbol in file.symbols() {
        let name = symbol.name().unwrap_or_default();
        let address = symbol.address() as u32;
        // These tell what follows: code or data. That of RISC-V can name the core.
        let is_mark = |mark: &str| name == mark || name.starts_with(&format!("{mark}."));
        if is_mark("$t") || is_mark("$d") || !is_arm && name.starts_with("$x") {
            constants.insert(address, name.starts_with("$d"));
        } else if symbol.kind() == SymbolKind::Text
            && symbol.is_definition()
            // Thumb code has an odd address.
            && (!is_arm || address & 1 == 1)
        {
            let start = address & !1;
            let end = start + symbol.size() as u32;
            let known = functions.entry(start).or_default();
            // The name that others see is the better one.
            if known.name.is_empty() || symbol.is_global() {
                known.name = name.to_owned();
            }
            known.end = known.end.max(end);
        }
    }
    // Functions in assembly often have no size.
    let starts: Vec<u32> = functions.keys().copied().collect();
    for (index, start) in starts.iter().enumerate() {
        let function = functions.get_mut(start).expect("a known function");
        if function.end == *start {
            let section = ends.range(..=u64::from(*start)).next_back();
            let section = section.map_or(*start, |(_, end)| *end as u32);
            let next = starts.get(index + 1).copied().unwrap_or(section);
            function.end = next.min(section);
        }
    }
    (functions, constants)
}

struct Walk<'a> {
    memory: &'a Memory<'a>,
    constants: &'a BTreeMap<u32, bool>,
    starts: &'a HashSet<u32>,
    /// Helpers that jump to a place in the function that called them.
    cases: &'a HashSet<u32>,
}

impl Walk<'_> {
    fn is_constant(&self, address: u32) -> bool {
        let mark = self.constants.range(..=address).next_back();
        mark.is_some_and(|(_, is_constant)| *is_constant)
    }

    /// Goes through all ways of a function and counts the bytes on the stack.
    fn follow(&self, start: u32, function: &mut Function) {
        let mut seen = HashSet::new();
        let mut open = vec![(start, 0u32)];
        let mut table = None;
        loop {
            while let Some((address, depth)) = open.pop() {
                self.straight(
                    start, address, depth, function, &mut seen, &mut open, &mut table,
                );
            }
            // The places that a table leads to are those that nothing else has
            // reached.
            let Some(depth) = table else { return };
            let mut address = start;
            while address < function.end && (seen.contains(&address) || self.is_constant(address)) {
                address += 2;
            }
            if address >= function.end {
                return;
            }
            open.push((address, depth));
        }
    }

    /// Up to the next jump or return.
    #[allow(clippy::too_many_arguments)]
    fn straight(
        &self,
        start: u32,
        mut address: u32,
        mut depth: u32,
        function: &mut Function,
        seen: &mut HashSet<u32>,
        open: &mut Vec<(u32, u32)>,
        table: &mut Option<u32>,
    ) {
        let mut registers = HashMap::new();
        // Registers with an address in the stack, and those that are below it by
        // an unknown number of bytes.
        let (mut copies, mut lower) = (HashSet::from([13]), HashSet::new());
        // Instructions left that may not run.
        let mut conditional = 0;
        while (start..function.end).contains(&address)
            && !self.is_constant(address)
            && !seen.contains(&address)
        {
            let code = self.memory.at(address);
            let Some(instruction) = code.and_then(|code| thumb::decode(address, code)) else {
                return;
            };
            // The second half is not another instruction.
            seen.extend((0..instruction.size).step_by(2).map(|half| address + half));
            function.floating |= instruction.floating;
            let is_conditional = conditional > 0;
            conditional = u8::saturating_sub(conditional, 1);
            let mut ends = false;
            let mut go = |target: u32, function: &mut Function| {
                let inside = (start..function.end).contains(&target);
                if inside && (target == start || !self.starts.contains(&target)) {
                    open.push((target, depth));
                } else {
                    function.calls.push((depth, target));
                }
            };
            match instruction.step {
                Step::Next => {}
                Step::Move(bytes) => depth = depth.saturating_add_signed(bytes),
                Step::Copy(register) => {
                    copies.insert(register);
                    lower.remove(&register);
                }
                Step::Subtract { to, from } => {
                    if copies.contains(&from) || lower.contains(&from) {
                        lower.insert(to);
                    } else {
                        lower.remove(&to);
                    }
                    copies.remove(&to);
                }
                // Mostly the old value comes back at the end of a function.
                Step::Set(register) => {
                    if lower.contains(&register) {
                        function.limits.insert(Limit::Dynamic);
                    }
                }
                Step::Load(register, place) => {
                    registers.insert(register, self.memory.word(place));
                }
                Step::MoveBy { register, add } => {
                    match registers.get(&register).copied().flatten() {
                        Some(value) => {
                            let value = if add { value.wrapping_neg() } else { value };
                            depth = depth.saturating_add_signed(value as i32);
                        }
                        None if add => {}
                        None => {
                            function.limits.insert(Limit::Dynamic);
                        }
                    }
                }
                Step::Call(target) => {
                    if self.cases.contains(&target) {
                        *table = Some(depth);
                        ends = true;
                    }
                    function.calls.push((depth, target));
                }
                Step::CallPointer => {
                    function.limits.insert(Limit::Pointer);
                }
                Step::Conditional(count) => conditional = count,
                Step::Branch(target) => go(target, function),
                Step::Jump(target) => {
                    go(target, function);
                    ends = true;
                }
                Step::JumpTo(place) => {
                    match self.memory.word(place) {
                        Some(target) => go(target & !1, function),
                        None => {
                            function.limits.insert(Limit::Pointer);
                        }
                    }
                    ends = true;
                }
                Step::JumpPointer => {
                    function.limits.insert(Limit::Pointer);
                    ends = true;
                }
                Step::Table => {
                    *table = Some(depth);
                    ends = true;
                }
                Step::Return => ends = true,
            }
            function.own = function.own.max(depth);
            if ends && !is_conditional {
                return;
            }
            address += instruction.size;
        }
    }
}

/// The function that starts the program, and those for interrupts.
fn vectors(memory: &Memory, functions: &BTreeMap<u32, Function>) -> Vec<(u32, Kind)> {
    let function = |word: u32| (word & 1 == 1).then(|| functions.get_key_value(&(word & !1)));
    for (start, data) in &memory.0 {
        let words: Vec<u32> = data
            .as_chunks::<4>()
            .0
            .iter()
            .take(MOST_VECTORS)
            .map(|bytes| u32::from_le_bytes(*bytes))
            .collect();
        // First the end of the stack in RAM, then the first function.
        let [stack, reset, rest @ ..] = &words[..] else {
            continue;
        };
        let in_ram = (0x1000_0000..0x4000_0000).contains(stack) && stack % 4 == 0;
        let Some(Some((reset, _))) = function(*reset).filter(|_| in_ram && start % 128 == 0) else {
            continue;
        };
        let mut found = vec![*reset];
        for word in rest {
            match function(*word) {
                Some(Some((address, _))) if !found.contains(address) => found.push(*address),
                _ => {}
            }
        }
        let kinds = std::iter::once(Kind::Start).chain(std::iter::repeat(Kind::Interrupt));
        return found.into_iter().zip(kinds).collect();
    }
    Vec::new()
}

/// Many linker scripts keep a part of the RAM, only to check that it fits.
fn reserved(file: &object::File) -> Option<u64> {
    let names = [
        "_Min_Stack_Size",
        "__stack_size__",
        "__STACK_SIZE",
        "_stack_size",
    ];
    let symbol = file
        .symbols()
        .find(|symbol| symbol.name().is_ok_and(|name| names.contains(&name)));
    if let Some(symbol) = symbol {
        return Some(symbol.address()).filter(|size| *size > 0);
    }
    let sections = file.sections().filter(|section| {
        let name = section.name().unwrap_or_default().to_ascii_lowercase();
        name.contains("stack") && !name.contains("heap") && !name.contains("note")
    });
    Some(sections.map(|section| section.size()).sum()).filter(|size| *size > 0)
}

#[derive(Clone, Default)]
struct Worst {
    bytes: u64,
    limits: BTreeSet<Limit>,
    /// The next function of the deepest path, with the bytes at its call.
    next: Option<(u32, u32)>,
}

struct Search<'a> {
    functions: &'a BTreeMap<u32, Function>,
    /// Functions that can come back to themselves, by the circle they are in.
    circles: HashMap<u32, usize>,
    known: HashMap<u32, Worst>,
    steps: usize,
}

impl<'a> Search<'a> {
    fn new(functions: &'a BTreeMap<u32, Function>) -> Self {
        Self {
            functions,
            circles: circles(functions),
            known: HashMap::new(),
            steps: 0,
        }
    }

    fn worst(&mut self, address: u32, above: &mut Vec<u32>) -> Worst {
        if let Some(known) = self.known.get(&address) {
            return known.clone();
        }
        let Some(function) = self.functions.get(&address) else {
            // Code without a name, such as a part of the chip's ROM.
            return Worst {
                limits: [Limit::Unknown].into(),
                ..Worst::default()
            };
        };
        let mut worst = Worst {
            bytes: function.own.into(),
            limits: function.limits.clone(),
            next: None,
        };
        let circle = self.circles.get(&address).copied();
        let is_first = circle.is_none_or(|circle| {
            let mut above = above.iter();
            !above.any(|other| self.circles.get(other) == Some(&circle))
        });
        if circle.is_some() {
            worst.limits.insert(Limit::Recursion);
        }
        above.push(address);
        for (depth, target) in &function.calls {
            self.steps += 1;
            let in_circle = circle.is_some() && self.circles.get(target).copied() == circle;
            if above.contains(target) || in_circle && self.steps > MOST_STEPS {
                continue;
            }
            let below = self.worst(*target, above);
            worst.limits.extend(&below.limits);
            let bytes = u64::from(*depth) + below.bytes;
            if bytes > worst.bytes || bytes == worst.bytes && worst.next.is_none() {
                worst.bytes = bytes;
                worst.next = Some((*depth, *target));
            }
        }
        above.pop();
        // In the middle of a circle, the result depends on the way there.
        if is_first {
            self.steps = 0;
            self.known.insert(address, worst.clone());
        }
        worst
    }
}

fn entries(functions: &BTreeMap<u32, Function>, vectors: &[(u32, Kind)]) -> Vec<Entry> {
    let called: HashSet<u32> = functions
        .iter()
        .flat_map(|(from, function)| {
            let targets = function.calls.iter().map(|(_, target)| *target);
            let targets = targets.chain(function.savers.iter().copied());
            targets.filter(move |target| target != from)
        })
        .collect();
    let mut starts = vectors.to_vec();
    let is_start = |address: &u32| vectors.iter().any(|(start, _)| start == address);
    let others = functions
        .keys()
        .filter(|address| !called.contains(address) && !is_start(address));
    starts.extend(others.map(|address| (*address, Kind::Pointer)));
    let mut search = Search::new(functions);
    let entries = starts.into_iter().map(|(address, kind)| {
        let worst = search.worst(address, &mut Vec::new());
        Entry {
            name: functions[&address].name.clone(),
            kind,
            bytes: worst.bytes,
            path: path(&mut search, address, &worst),
            at_least: worst.limits,
        }
    });
    let mut entries: Vec<_> = entries.collect();
    entries.sort_by(|a, b| {
        let order = |entry: &Entry| entry.kind as u8;
        order(a)
            .cmp(&order(b))
            .then(b.bytes.cmp(&a.bytes))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

fn path(search: &mut Search, start: u32, worst: &Worst) -> Vec<Call> {
    let mut path = Vec::new();
    let (mut address, mut worst) = (start, worst.clone());
    let mut above = vec![];
    loop {
        let function = search.functions.get(&address);
        let name = function.map_or_else(|| format!("{address:#010x}"), |f| f.name.clone());
        let own = function.map_or(0, |function| function.own);
        let bytes = worst.next.map_or(own, |(depth, _)| depth);
        path.push(Call {
            function: name,
            bytes: bytes.into(),
        });
        let Some((_, next)) = worst.next else {
            return path;
        };
        above.push(address);
        worst = search.worst(next, &mut above);
        address = next;
    }
}

/// Gives a number to each group of functions that can call each other again.
/// This is Tarjan's algorithm, without recursion of its own.
fn circles(functions: &BTreeMap<u32, Function>) -> HashMap<u32, usize> {
    let mut circles = HashMap::new();
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut low: HashMap<u32, usize> = HashMap::new();
    let mut stack = Vec::new();
    let mut waiting = HashSet::new();
    for root in functions.keys() {
        if index.contains_key(root) {
            continue;
        }
        let mut work = vec![(*root, 0)];
        while let Some((address, position)) = work.pop() {
            if position == 0 {
                index.insert(address, index.len());
                low.insert(address, index[&address]);
                stack.push(address);
                waiting.insert(address);
            }
            let calls = functions.get(&address).map_or(&[][..], |f| &f.calls);
            if let Some((_, target)) = calls.get(position) {
                work.push((address, position + 1));
                if !index.contains_key(target) {
                    work.push((*target, 0));
                } else if waiting.contains(target) {
                    let least = low[&address].min(index[target]);
                    low.insert(address, least);
                }
                continue;
            }
            if let Some((above, _)) = work.last() {
                let least = low[above].min(low[&address]);
                low.insert(*above, least);
            }
            if low[&address] == index[&address] {
                let from = stack.iter().rposition(|other| *other == address);
                let group = stack.split_off(from.expect("still on the stack"));
                let itself = calls.iter().any(|(_, target)| *target == address);
                for member in &group {
                    waiting.remove(member);
                    if group.len() > 1 || itself {
                        circles.insert(*member, index[&address]);
                    }
                }
            }
        }
    }
    circles
}

#[cfg(test)]
mod tests;
