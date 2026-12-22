//! ThreadX, for one core. It has complete lists of everything.

use api::{Object, ObjectKind, Thread, ThreadState, Timer, Waiter};

use super::{Found, MOST, Reader, object, saved, stack};
use crate::{Result, error};

/// Fills each new stack.
const PATTERN: u8 = 0xEF;

pub(super) fn threads(reader: &mut Reader) -> Result<Vec<Found>> {
    let ids = list("TX_THREAD", "thread", "_tx_thread_created", reader);
    if ids.is_empty() {
        return error("ThreadX has no threads yet");
    }
    // None while the chip waits for the next interrupt.
    let running = reader.pointer("_tx_thread_current_ptr");
    let threads = ids.into_iter();
    let mut found: Vec<_> = threads
        .filter_map(|id| describe(id, running == Some(id), reader))
        .collect();
    // A lower number is more important here.
    found.sort_by_key(|one| (one.thread.priority, one.thread.name.clone(), one.thread.id));
    Ok(found)
}

/// The members of a list whose last entry leads to the first one again.
fn list(structure: &str, part: &str, variable: &str, reader: &mut Reader) -> Vec<u32> {
    let first = reader.pointer(&format!("{variable}_ptr")).unwrap_or(0);
    let count = reader.unsigned(&format!("{variable}_count")).unwrap_or(0);
    circle(first, count, reader, |one| {
        format!("(({structure} *){one:#x})->tx_{part}_created_next")
    })
}

fn circle(first: u32, count: u32, reader: &mut Reader, next: impl Fn(u32) -> String) -> Vec<u32> {
    let mut found = Vec::new();
    let mut one = first;
    while one != 0 && found.len() < (count as usize).min(MOST) && !found.contains(&one) {
        found.push(one);
        one = reader.pointer(&next(one)).unwrap_or(0);
    }
    found
}

fn describe(id: u32, runs: bool, reader: &mut Reader) -> Option<Found> {
    let thread = format!("((TX_THREAD *){id:#x})->tx_thread_");
    let number = reader.unsigned(&format!("{thread}state"))?;
    let start = reader.pointer(&format!("{thread}stack_start"))?;
    let size = reader.unsigned(&format!("{thread}stack_size"))?;
    let top = reader.pointer(&format!("{thread}stack_ptr"))?;
    let priority = reader.unsigned(&format!("{thread}priority"));
    Some(Found {
        thread: Thread {
            id,
            name: reader.thread_name(id),
            state: if runs {
                ThreadState::Running
            } else {
                state(number)
            },
            core: None,
            priority: priority.unwrap_or(0) as i32,
            stack: Some(stack(start, size)),
            frame: 0,
            function: None,
            location: None,
        },
        pattern: Some(PATTERN),
        saved: saved::threadx(top, reader),
    })
}

/// From `TX_READY` and the numbers after it.
fn state(number: u32) -> ThreadState {
    match number {
        0 | 14 => ThreadState::Ready,
        1 | 2 => ThreadState::Ended,
        3 => ThreadState::Suspended,
        4 => ThreadState::Sleeping,
        _ => ThreadState::Waiting,
    }
}

/// The structure, the start of the names of its members, the list of all and
/// what it is.
const OBJECTS: [(&str, &str, &str, ObjectKind); 7] = [
    ("TX_QUEUE", "queue", "_tx_queue", ObjectKind::Queue),
    (
        "TX_SEMAPHORE",
        "semaphore",
        "_tx_semaphore",
        ObjectKind::Semaphore,
    ),
    ("TX_MUTEX", "mutex", "_tx_mutex", ObjectKind::Mutex),
    (
        "TX_EVENT_FLAGS_GROUP",
        "event_flags_group",
        "_tx_event_flags",
        ObjectKind::Events,
    ),
    ("TX_TIMER", "timer", "_tx_timer", ObjectKind::Timer),
    (
        "TX_BLOCK_POOL",
        "block_pool",
        "_tx_block_pool",
        ObjectKind::Memory,
    ),
    (
        "TX_BYTE_POOL",
        "byte_pool",
        "_tx_byte_pool",
        ObjectKind::Memory,
    ),
];

pub(super) fn objects(reader: &mut Reader) -> Vec<Object> {
    let mut found = Vec::new();
    for (structure, part, variable, kind) in OBJECTS {
        for id in list(structure, part, &format!("{variable}_created"), reader) {
            let members = format!("(({structure} *){id:#x})->tx_{part}_");
            found.push(describe_object(id, kind, part, &members, reader));
        }
    }
    found
}

fn describe_object(
    id: u32,
    kind: ObjectKind,
    part: &str,
    members: &str,
    reader: &mut Reader,
) -> Object {
    let name = reader.text_at(&format!("{members}name"));
    let mut found = object(id, kind, name);
    let mut number = |name: &str| reader.unsigned(&format!("{members}{name}"));
    match part {
        "queue" => (found.count, found.most) = (number("enqueued"), number("capacity")),
        "semaphore" => found.count = number("count"),
        "mutex" => found.count = number("ownership_count"),
        "event_flags_group" => found.bits = number("current"),
        "block_pool" | "byte_pool" => {
            let all = if part == "block_pool" {
                "total"
            } else {
                "size"
            };
            found.most = number(all);
            let free = number("available").unwrap_or(0);
            found.count = found.most.map(|all| all.saturating_sub(free));
        }
        _ => {
            found.timer = Some(timer(
                &format!("{members}internal.tx_timer_internal_"),
                reader,
            ))
        }
    }
    if kind == ObjectKind::Mutex {
        let owner = reader.pointer(&format!("{members}owner"));
        let owner = owner.filter(|owner| *owner != 0 && found.count > Some(0));
        found.owner = owner.map(|owner| reader.thread_name(owner));
    }
    let sends = kind == ObjectKind::Queue && found.count == found.most;
    let first = reader.pointer(&format!("{members}suspension_list"));
    let count = reader.unsigned(&format!("{members}suspended_count"));
    let waiting = circle(first.unwrap_or(0), count.unwrap_or(0), reader, |one| {
        format!("((TX_THREAD *){one:#x})->tx_thread_suspended_next")
    });
    let waiter = |thread| Waiter {
        thread,
        name: reader.thread_name(thread),
        sends,
    };
    found.waiting = waiting.into_iter().map(waiter).collect();
    found
}

fn timer(members: &str, reader: &mut Reader) -> Timer {
    let list = reader.pointer(&format!("{members}list_head"));
    let period = reader.unsigned(&format!("{members}re_initialize_ticks"));
    let remaining = reader.unsigned(&format!("{members}remaining_ticks"));
    let wheel = ["list_start", "list_end", "current_ptr"];
    let wheel = wheel.map(|name| reader.pointer(&format!("_tx_timer_{name}")));
    let left = match (list, remaining, wheel) {
        (Some(list), Some(remaining), [Some(start), Some(end), Some(now)]) if list != 0 => {
            Some(left(list, remaining, start..end, now))
        }
        _ => None,
    };
    Timer {
        active: list.is_some_and(|list| list != 0),
        period: period.filter(|ticks| *ticks != 0),
        left,
        function: reader.function(&format!("{members}timeout_function")),
    }
}

/// The timers hang in a wheel with a place for each tick. Those with more ticks
/// than the wheel has places go around several times.
fn left(place: u32, remaining: u32, wheel: std::ops::Range<u32>, now: u32) -> u32 {
    let places = wheel.end.saturating_sub(wheel.start) / 4;
    let rounds = remaining.saturating_sub(places);
    if !wheel.contains(&place) || !wheel.contains(&now) {
        // It ends right now.
        return rounds;
    }
    let ahead = if place >= now {
        (place - now) / 4
    } else {
        places - (now - place) / 4
    };
    rounds + ahead + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_ticks_around_the_wheel() {
        // 32 places, now at the third one.
        let wheel = 0x100..0x180;
        let left = |place, remaining| left(place, remaining, wheel.clone(), 0x108);
        assert_eq!(left(0x108, 1), 1);
        assert_eq!(left(0x114, 4), 4);
        // Behind the end of the wheel.
        assert_eq!(left(0x104, 32), 32);
        assert_eq!(left(0x114, 50), 22);
        // In a list outside of the wheel, while it ends.
        assert_eq!(left(0x200, 5), 0);
        assert_eq!(left(0x200, 50), 18);
    }
}
