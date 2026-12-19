//! Zephyr. It has a list of its threads only with some options.

use api::{Thread, ThreadState};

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
