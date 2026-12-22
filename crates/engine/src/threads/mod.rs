//! The threads of an operating system, read from its own variables.
//!
//! Nothing must be added to the program, except for Zephyr, which has a list
//! of its threads only on request. Each system has a file here that fills in
//! [`Found`], and the rest is the same for all.

mod freertos;
mod saved;
mod threadx;
mod zephyr;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use api::{Object, ObjectKind, Objects, StackUse, Thread, ThreadStack, ThreadState, Threads};
use project::stack::Needs;
use symbols::{Context, Program};

use crate::{Result, core::Core, error};
use saved::Saved;

/// More are the sign of a damaged list.
const MOST: usize = 256;
/// Of a name that the program gave to an object.
const LONGEST: u32 = 64;
/// The memory is read in blocks of this size. The entries of a system are small
/// and lie close to each other.
const BLOCK: u32 = 64;
/// All registers of any core need less than this.
const MOST_SAVED: u32 = 1024;

/// A thread as a system describes it.
struct Found {
    thread: Thread,
    /// How the system fills a new stack, if it does.
    pattern: Option<u8>,
    saved: Option<Saved>,
}

struct System {
    name: &'static str,
    /// A function that is always in the main folder of its source.
    function: &'static str,
    /// Folders of the system, seen from the one of the function. Others can
    /// have examples, which belong to the user.
    folders: &'static [&'static str],
    /// Only programs with this system have it.
    variable: &'static str,
    threads: fn(&mut Reader) -> Result<Vec<Found>>,
    objects: fn(&mut Reader) -> Vec<Object>,
}

const SYSTEMS: [System; 3] = [
    System {
        name: "Zephyr",
        function: "z_cstart",
        folders: &[".", "../arch", "../include", "../lib", "../subsys"],
        variable: "_kernel",
        threads: zephyr::threads,
        objects: zephyr::objects,
    },
    System {
        name: "FreeRTOS",
        function: "vTaskSwitchContext",
        folders: &["."],
        variable: "pxReadyTasksLists",
        threads: freertos::threads,
        objects: freertos::objects,
    },
    System {
        name: "ThreadX",
        function: "_tx_initialize_kernel_enter",
        folders: &["."],
        variable: "_tx_thread_created_ptr",
        threads: threadx::threads,
        objects: threadx::objects,
    },
];

impl System {
    fn variable(&self, program: &Program) -> bool {
        program.symbol(self.variable).is_some()
    }

    fn folders(&self, program: &Program) -> Vec<PathBuf> {
        let address = program.symbol(self.function).map(|address| address & !1);
        let location = address.and_then(|address| program.location(address));
        let main = location.as_ref().and_then(|place| place.file.parent());
        let Some(main) = main else {
            return Vec::new();
        };
        let folders = self.folders.iter();
        let folder = |name: &&str| match name.strip_prefix("../") {
            Some(name) => main.with_file_name(name),
            None => main.to_owned(),
        };
        folders.map(folder).collect()
    }
}

/// The function that has called the system, or the innermost one if the thread
/// did not call it.
fn own_function(frames: &[symbols::Frame], system: &[PathBuf]) -> usize {
    let is_system = |frame: &symbols::Frame| {
        let location = frame.location.as_ref();
        location.is_some_and(|location| is_system(&location.file, system))
    };
    let called = frames.iter().position(is_system).unwrap_or(0);
    let rest = frames.iter().enumerate().skip(called);
    let mut own = rest.filter(|(_, frame)| frame.location.is_some() && !is_system(frame));
    own.next().map_or(0, |(index, _)| index)
}

fn is_system(file: &Path, folders: &[PathBuf]) -> bool {
    // Zephyr writes a part of itself into the build folder of the project.
    let generated = Path::new("include/generated");
    folders.iter().any(|folder| file.starts_with(folder))
        || file.ancestors().any(|parent| parent.ends_with(generated))
}

/// The threads now, and the registers of those that wait.
pub(crate) struct List {
    pub threads: Threads,
    saved: HashMap<u32, Saved>,
    /// The active functions of each thread, with the bytes above them.
    active: HashMap<u32, Vec<(u32, u32)>>,
    /// The most that was saved of a thread that waits.
    context: u32,
    /// Whether the highest use of each stack was read.
    pub with_highest: bool,
}

/// The name of the system in the program.
pub(crate) fn system(program: &Program) -> Option<&'static str> {
    let has = |system: &&System| system.variable(program);
    SYSTEMS.iter().find(has).map(|system| system.name)
}

/// The variable with the thread that runs, for programs with one core.
pub(crate) fn current(program: &Program) -> Option<&'static str> {
    let variables = [
        "pxCurrentTCB",
        "_kernel.cpus[0].current",
        // The one that shall run. ThreadX writes the current one again and again
        // while it has nothing to do, which is more than SWO can carry.
        "_tx_thread_execute_ptr",
    ];
    system(program)?;
    variables
        .into_iter()
        .find(|variable| program.fixed_place(variable).is_ok())
}

/// Also possible while the core runs.
pub(crate) fn name(program: &Program, core: &mut Core, id: u32) -> String {
    Reader::new(program, core).thread_name(id)
}

/// Queues, semaphores, timers and the like. The core must be halted.
pub(crate) fn objects(program: &Program, core: &mut Core) -> Result<Objects> {
    let mut systems = SYSTEMS.iter();
    let Some(system) = systems.find(|system| system.variable(program)) else {
        return error("the program has no threads of FreeRTOS, Zephyr or ThreadX");
    };
    let mut objects = (system.objects)(&mut Reader::new(program, core));
    objects.sort_by(|a, b| {
        let key = |one: &Object| (one.kind, one.name.is_none(), one.name.clone(), one.id);
        key(a).cmp(&key(b))
    });
    Ok(Objects {
        system: system.name.into(),
        objects,
        // Zephyr writes its settings into the table of symbols.
        ticks_per_second: program.symbol("CONFIG_SYS_CLOCK_TICKS_PER_SEC"),
    })
}

impl List {
    /// The core must be halted. `frames` are the functions that run now.
    pub fn read(
        program: &Program,
        core: &mut Core,
        frames: &[symbols::Frame],
        with_highest: bool,
    ) -> Result<Self> {
        let reader = &mut Reader::new(program, core);
        for system in SYSTEMS {
            if system.variable(program) {
                let found = (system.threads)(reader)?;
                return Ok(Self::new(&system, found, frames, with_highest, reader));
            }
        }
        error("the program has no threads of FreeRTOS, Zephyr or ThreadX")
    }

    fn new(
        system: &System,
        found: Vec<Found>,
        running: &[symbols::Frame],
        with_highest: bool,
        reader: &mut Reader,
    ) -> Self {
        let folders = system.folders(reader.program);
        let pointers = running.iter().filter_map(|frame| frame.stack_pointer());
        let pointers: Vec<u32> = pointers.collect();
        let mut saved = HashMap::new();
        let mut active = HashMap::new();
        let mut context = 0;
        let mut threads = Vec::new();
        for mut one in found {
            let thread = &mut one.thread;
            if let Some(stack) = &mut thread.stack {
                let end = stack.start + stack.size;
                let top = match (&one.saved, thread.state) {
                    // The chip has the real value. In an interrupt, the one of
                    // the thread is further behind.
                    (_, ThreadState::Running) => {
                        let own = |sp: &&u32| (stack.start..=end).contains(*sp);
                        pointers.iter().find(own).copied()
                    }
                    (Some(saved), _) => Some(saved.stack),
                    (None, _) => None,
                };
                stack.used = top.map(|top| end.saturating_sub(top));
                stack.highest = one
                    .pattern
                    .filter(|_| with_highest)
                    .and_then(|pattern| reader.highest(stack.start, stack.size, pattern))
                    // Registers that were never used are saved with the pattern.
                    .map(|highest| highest.max(stack.used.unwrap_or(0)));
            }
            let is_here = thread.stack.is_none_or(|stack| stack.used.is_some());
            if thread.state == ThreadState::Running
                && is_here
                && let Some(now) = running.first()
            {
                active.insert(thread.id, above(running, thread.stack));
                thread.function = Some(now.function.clone());
                thread.location = now.location.clone();
            }
            if let Some(registers) = one.saved
                && thread.state != ThreadState::Running
            {
                let frames = registers.unwind(reader.program, reader);
                active.insert(thread.id, above(&frames, thread.stack));
                let first = frames.first().and_then(|frame| frame.stack_pointer());
                let bytes = first.and_then(|sp| sp.checked_sub(registers.stack));
                context = context.max(bytes.filter(|bytes| *bytes < MOST_SAVED).unwrap_or(0));
                thread.frame = own_function(&frames, &folders);
                if let Some(frame) = frames.into_iter().nth(thread.frame) {
                    thread.function = Some(frame.function);
                    thread.location = frame.location;
                }
                saved.insert(thread.id, registers);
            }
            threads.push(one.thread);
        }
        let threads = Threads {
            system: system.name.into(),
            threads,
            selected: None,
        };
        Self {
            threads,
            saved,
            active,
            context,
            with_highest,
        }
    }

    /// Compares each stack with what the code of its thread can need.
    pub fn add_needs(&mut self, needs: &Needs) {
        let context = u64::from(self.context).max(needs.interrupt_frame);
        for thread in &mut self.threads.threads {
            let (Some(stack), Some(active)) = (&mut thread.stack, self.active.get(&thread.id))
            else {
                continue;
            };
            // Each active function tells what it can still call. An outer one
            // often calls the next one through a pointer, so the most counts.
            let all = active.iter().filter_map(|(address, above)| {
                let (bytes, is_more) = needs.at(*address)?;
                Some((u64::from(*above) + bytes + context, is_more))
            });
            if let Some((bytes, is_more)) = all.max() {
                stack.needed = Some(bytes.try_into().unwrap_or(u32::MAX));
                stack.needs_more = is_more;
            }
        }
    }

    /// Of one thread, or of the one that the core runs.
    pub fn stack_use(&self, id: Option<u32>) -> Option<StackUse> {
        let mut threads = self.threads.threads.iter();
        let thread = threads.find(|thread| match id {
            Some(id) => thread.id == id,
            None => {
                let used = thread.stack.and_then(|stack| stack.used);
                thread.state == ThreadState::Running && used.is_some()
            }
        })?;
        let stack = thread.stack?;
        let most = stack.highest.or(stack.used)?;
        Some(StackUse {
            thread: Some(thread.name.clone()),
            top: stack.start + stack.size,
            limit: stack.start,
            below: "other memory".into(),
            used: stack.used,
            overflow: most > stack.size,
            highest: stack.highest,
        })
    }

    pub fn find(&self, id: u32) -> Option<&Thread> {
        self.threads.threads.iter().find(|thread| thread.id == id)
    }

    /// The functions of a thread that waits.
    pub fn frames(&self, id: u32, program: &Program, core: &mut Core) -> Vec<symbols::Frame> {
        let saved = self.saved.get(&id);
        saved.map_or_else(Vec::new, |saved| saved.unwind(program, core))
    }
}

/// The functions that use this stack, with the bytes above each of them.
fn above(frames: &[symbols::Frame], stack: Option<ThreadStack>) -> Vec<(u32, u32)> {
    let Some(stack) = stack else {
        return Vec::new();
    };
    let end = stack.start + stack.size;
    let places = frames.iter().filter_map(|frame| {
        let before = frame.stack_before()?;
        let is_here = (stack.start..=end).contains(&before);
        is_here.then(|| (frame.address, end - before))
    });
    places.collect()
}

/// Reads variables of the system by expressions, and each part of the memory
/// only once.
pub(crate) struct Reader<'a> {
    pub program: &'a Program,
    pub core: &'a mut Core,
    blocks: HashMap<u32, Option<[u8; BLOCK as usize]>>,
}

impl<'a> Reader<'a> {
    pub fn new(program: &'a Program, core: &'a mut Core) -> Self {
        Self {
            program,
            core,
            blocks: HashMap::new(),
        }
    }

    fn place(&mut self, expression: &str) -> Option<symbols::Place> {
        let program = self.program;
        program.place(expression, None, self).ok()
    }

    /// `None` if the program has no such variable, as many are optional.
    fn number(&mut self, expression: &str) -> Option<i64> {
        let place = self.place(expression)?;
        let program = self.program;
        program.integer(&place, None, self).ok()?
    }

    pub fn unsigned(&mut self, expression: &str) -> Option<u32> {
        self.number(expression).map(|value| value as u32)
    }

    fn thread_name(&mut self, id: u32) -> String {
        // ThreadX has no thread for the time when there is nothing to do.
        if id == 0 {
            return "idle".into();
        }
        let names = [
            format!("((TCB_t *){id:#x})->pcTaskName"),
            format!("((struct k_thread *){id:#x})->name"),
        ];
        let name = names.iter().find_map(|name| self.text(name));
        let name =
            name.or_else(|| self.text_at(&format!("((TX_THREAD *){id:#x})->tx_thread_name")));
        name.unwrap_or_else(|| format!("{id:#010x}"))
    }

    /// The name of the function that a pointer leads to.
    fn function(&mut self, expression: &str) -> Option<String> {
        let address = self.pointer(expression).filter(|address| *address != 0)?;
        let name = self.program.function_name(address & !1);
        name.map(str::to_owned)
    }

    /// The text that a pointer leads to.
    fn text_at(&mut self, expression: &str) -> Option<String> {
        let start = self.pointer(expression).filter(|address| *address != 0)?;
        let mut bytes = Vec::new();
        for index in 0..LONGEST {
            let mut byte = [0];
            if !self.memory(start.checked_add(index)?, &mut byte) {
                return None;
            }
            if byte[0] == 0 {
                break;
            }
            bytes.push(byte[0]);
        }
        let text = String::from_utf8(bytes).ok()?;
        let is_name = !text.is_empty() && !text.contains(char::is_control);
        is_name.then_some(text)
    }

    pub fn pointer(&mut self, expression: &str) -> Option<u32> {
        self.number(expression).map(|value| value as u32)
    }

    pub fn address(&mut self, expression: &str) -> Option<u32> {
        self.place(expression)?.address()
    }

    pub fn size(&mut self, expression: &str) -> Option<u32> {
        let place = self.place(expression)?;
        Some(self.program.size_of(&place))
    }

    pub fn word(&mut self, address: u32) -> Option<u32> {
        let mut bytes = [0; 4];
        self.memory(address, &mut bytes)
            .then(|| u32::from_le_bytes(bytes))
    }

    /// The text in an array of characters.
    fn text(&mut self, expression: &str) -> Option<String> {
        let place = self.place(expression)?;
        let size = self.program.size_of(&place).min(64);
        let mut bytes = vec![0; size as usize];
        if !self.memory(place.address()?, &mut bytes) {
            return None;
        }
        let end = bytes.iter().position(|byte| *byte == 0);
        bytes.truncate(end.unwrap_or(bytes.len()));
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (!text.is_empty()).then_some(text)
    }

    /// How much of a stack was ever used, if the rest still has the pattern.
    fn highest(&mut self, start: u32, size: u32, pattern: u8) -> Option<u32> {
        let mut free = 0;
        // Some systems put a mark of their own at the end.
        const MARK: u32 = 4;
        let mut first = MARK;
        'blocks: while free < size {
            let mut bytes = [0; 256];
            let part = &mut bytes[..(size - free).min(256) as usize];
            self.core.read_memory(start + free, part).ok()?;
            for byte in &part[first as usize..] {
                if *byte != pattern {
                    break 'blocks;
                }
                free += 1;
            }
            free += std::mem::take(&mut first);
        }
        (free > 0).then(|| size - free.min(size))
    }
}

impl Context for Reader<'_> {
    fn memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        for (index, byte) in data.iter_mut().enumerate() {
            let Some(at) = address.checked_add(index as u32) else {
                return false;
            };
            let start = at / BLOCK * BLOCK;
            let core = &mut *self.core;
            let block = self.blocks.entry(start).or_insert_with(|| {
                let mut block = [0; BLOCK as usize];
                let read = core.read_memory(start, &mut block);
                read.is_ok().then_some(block)
            });
            match block {
                Some(block) => *byte = block[(at - start) as usize],
                None => return false,
            }
        }
        true
    }

    /// The system has only variables with a fixed place.
    fn register(&mut self, _: u16) -> Option<u32> {
        None
    }
}

/// Without any content yet.
fn object(id: u32, kind: ObjectKind, name: Option<String>) -> Object {
    Object {
        id,
        kind,
        name,
        count: None,
        most: None,
        bits: None,
        owner: None,
        timer: None,
        waiting: Vec::new(),
    }
}

fn stack(start: u32, size: u32) -> ThreadStack {
    ThreadStack {
        start,
        size,
        used: None,
        highest: None,
        needed: None,
        needs_more: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_system_next_to_its_main_function() {
        let generated = Path::new("/app/build/zephyr/include/generated/zephyr/syscalls/kernel.h");
        let folders = [
            PathBuf::from("/zephyr/kernel"),
            PathBuf::from("/zephyr/arch"),
        ];
        assert!(is_system(generated, &folders));
        assert!(is_system(Path::new("/zephyr/kernel/msg_q.c"), &folders));
        assert!(!is_system(
            Path::new("/zephyr/samples/blinky/src/main.c"),
            &folders
        ));
    }
}
