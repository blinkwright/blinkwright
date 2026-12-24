//! Zephyr. It has a list of its threads only with some options.

use api::{Object, ObjectKind, Thread, ThreadState, Timer, Waiter};

use super::{Found, MOST, Reader, saved, stack};
use crate::{Error, Result};

/// Fills each new stack, with `CONFIG_INIT_STACKS`.
const PATTERN: u8 = 0xAA;

pub(super) fn threads(reader: &mut Reader) -> Result<Vec<Found>> {
    let running: Vec<u32> = (0..4)
        .map_while(|core| reader.pointer(&format!("_kernel.cpus[{core}].current")))
        .collect();
    let first = reader.pointer("_kernel.threads").ok_or_else(|| {
        Error(
            "Zephyr keeps no list of its threads. Add `CONFIG_DEBUG_THREAD_INFO=y`, \
             `CONFIG_THREAD_STACK_INFO=y` and `CONFIG_INIT_STACKS=y` to `prj.conf` and build again"
                .into(),
        )
    })?;
    let mut threads = Vec::new();
    let mut next = first;
    while next != 0 && threads.len() < MOST {
        let core = running.iter().position(|known| *known == next);
        let core = core.map(|core| (core as u32, running.len() > 1));
        threads.extend(describe(next, core, reader));
        next = reader
            .pointer(&format!("((struct k_thread *){next:#x})->next_thread"))
            .unwrap_or(0);
    }
    if threads.is_empty() {
        return Err(Error("Zephyr has not started yet".into()));
    }
    // A lower number is more important here.
    threads.sort_by_key(|one| (one.thread.priority, one.thread.name.clone()));
    Ok(threads)
}

/// `core` is its number, and whether there are several.
fn describe(id: u32, core: Option<(u32, bool)>, reader: &mut Reader) -> Option<Found> {
    let thread = format!("((struct k_thread *){id:#x})");
    let flags = reader.number(&format!("{thread}->base.thread_state"))? as u32;
    let start = reader.pointer(&format!("{thread}->stack_info.start"));
    let size = reader.pointer(&format!("{thread}->stack_info.size"));
    let architecture = reader.core.architecture;
    Some(Found {
        thread: Thread {
            id,
            name: reader
                .text(&format!("{thread}->name"))
                .unwrap_or_else(|| format!("{id:#010x}")),
            state: if core.is_some() {
                ThreadState::Running
            } else {
                state(flags)
            },
            core: core.filter(|(_, several)| *several).map(|(core, _)| core),
            priority: reader.number(&format!("{thread}->base.prio")).unwrap_or(0) as i32,
            stack: start.zip(size).map(|(start, size)| stack(start, size)),
            frame: 0,
            function: None,
            location: None,
        },
        pattern: Some(PATTERN),
        saved: saved::zephyr(&thread, architecture, reader),
    })
}

/// From the bits of `thread_state`.
fn state(flags: u32) -> ThreadState {
    let is = |bit: u32| flags & (1 << bit) != 0;
    if is(3) || is(5) {
        ThreadState::Ended
    } else if is(4) || is(6) {
        ThreadState::Suspended
    } else if is(1) {
        ThreadState::Waiting
    } else if is(2) {
        ThreadState::Sleeping
    } else {
        ThreadState::Ready
    }
}

const OBJECTS: [(&str, ObjectKind); 9] = [
    ("k_msgq", ObjectKind::Queue),
    ("k_fifo", ObjectKind::Queue),
    ("k_lifo", ObjectKind::Queue),
    ("k_queue", ObjectKind::Queue),
    ("k_sem", ObjectKind::Semaphore),
    ("k_mutex", ObjectKind::Mutex),
    ("k_event", ObjectKind::Events),
    ("k_timer", ObjectKind::Timer),
    ("k_mem_slab", ObjectKind::Memory),
];

/// The objects in the variables of the program and of Zephyr itself.
pub(super) fn objects(reader: &mut Reader) -> Vec<Object> {
    let waiting = waiting(reader);
    let mut found: Vec<Object> = Vec::new();
    for one in reader.program.instances(&OBJECTS.map(|(name, _)| name)) {
        let id = match one.is_pointer {
            true => reader.word(one.address).unwrap_or(0),
            false => one.address,
        };
        // Most pointers lead to variables, which have the better name.
        let known = found.iter_mut().find(|object| object.id == id);
        if let Some(known) = known {
            if !one.is_pointer {
                known.name = Some(one.name);
            }
            continue;
        }
        if id != 0 && found.len() < MOST {
            found.extend(describe_object(
                id,
                &one.structure,
                one.name,
                &waiting,
                reader,
            ));
        }
    }
    found
}

/// Each thread that waits, with the address of what holds it up.
fn waiting(reader: &mut Reader) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    let mut next = reader.pointer("_kernel.threads").unwrap_or(0);
    for _ in 0..MOST {
        if next == 0 {
            break;
        }
        let thread = format!("((struct k_thread *){next:#x})");
        let queue = reader.pointer(&format!("{thread}->base.pended_on"));
        found.extend(queue.filter(|queue| *queue != 0).map(|queue| (next, queue)));
        next = reader
            .pointer(&format!("{thread}->next_thread"))
            .unwrap_or(0);
    }
    found
}

fn describe_object(
    id: u32,
    structure: &str,
    name: String,
    waiting: &[(u32, u32)],
    reader: &mut Reader,
) -> Option<Object> {
    let (_, kind) = OBJECTS.iter().find(|(name, _)| *name == structure)?;
    let object = format!("((struct {structure} *){id:#x})");
    let object = match structure {
        "k_fifo" | "k_lifo" => format!("{object}->_queue."),
        _ => format!("{object}->"),
    };
    let queue = format!("{object}wait_q");
    // Without a start, the program has not prepared it yet.
    if reader.pointer(&format!("{queue}.waitq.head")) == Some(0) {
        return None;
    }
    let queue = reader.address(&queue)?;
    let mut number = |name: &str| reader.unsigned(&format!("{object}{name}"));
    let mut found = super::object(id, *kind, Some(name));
    match structure {
        "k_msgq" => (found.count, found.most) = (number("used_msgs"), number("max_msgs")),
        "k_sem" => (found.count, found.most) = (number("count"), number("limit")),
        "k_mem_slab" => {
            (found.count, found.most) = (number("info.num_used"), number("info.num_blocks"));
        }
        "k_mutex" => found.count = number("lock_count"),
        "k_event" => found.bits = number("events"),
        "k_timer" => found.timer = Some(timer(&object, reader)),
        _ => {}
    }
    if !is_possible(&found) {
        return None;
    }
    if *kind == ObjectKind::Mutex {
        let owner = reader.pointer(&format!("{object}owner"));
        let owner = owner.filter(|owner| *owner != 0);
        found.owner = owner.map(|owner| reader.thread_name(owner));
    }
    let is_full = structure == "k_msgq" && found.count == found.most;
    let here = waiting.iter().filter(|(_, place)| *place == queue);
    found.waiting = here
        .map(|(thread, _)| Waiter {
            thread: *thread,
            name: reader.thread_name(*thread),
            sends: is_full,
        })
        .collect();
    Some(found)
}

/// A pointer may still lead to where an object was on the stack of a function
/// that has returned. There are other values now, and more than the most.
fn is_possible(object: &Object) -> bool {
    match (object.count, object.most) {
        (Some(count), Some(most)) => count <= most,
        _ => true,
    }
}

/// The time that is left is not known exactly, because Zephyr counts the ticks
/// only when something happens.
fn timer(object: &str, reader: &mut Reader) -> Timer {
    // It depends on how this Zephyr sorts its timers.
    let queued = ["node.next", "heap_handle.idx", "height"];
    let queued = queued
        .iter()
        .find_map(|name| reader.number(&format!("{object}timeout.{name}")));
    let period = reader.number(&format!("{object}period.ticks"));
    Timer {
        active: queued.is_some_and(|value| value != 0),
        // `K_NO_WAIT` and `K_FOREVER`.
        period: period.filter(|ticks| *ticks > 0).map(|ticks| ticks as u32),
        left: None,
        function: reader.function(&format!("{object}expiry_fn")),
    }
}

#[cfg(test)]
mod tests {
    use api::ObjectKind;

    use super::{super::object, is_possible};

    #[test]
    fn leaves_out_objects_that_are_gone() {
        let mut semaphore = object(0x2000_0000, ObjectKind::Semaphore, None);
        assert!(is_possible(&semaphore), "without a limit");
        (semaphore.count, semaphore.most) = (Some(10), Some(10));
        assert!(is_possible(&semaphore));
        semaphore.count = Some(80_077);
        assert!(!is_possible(&semaphore));
    }
}
