//! FreeRTOS, also the version of Espressif for two cores.

use api::{Thread, ThreadState};
use probe::Architecture;

use super::{Found, MOST, Reader, saved, stack};
use crate::{Result, error};

/// Fills each new stack.
const PATTERN: u8 = 0xA5;
/// Marks the part before a piece of memory from the heap as used.
const USED: u32 = 1 << 31;

pub(super) fn threads(reader: &mut Reader) -> Result<Vec<Found>> {
    let running = running(reader);
    if running.is_empty() {
        return error("FreeRTOS has not started yet");
    }
    let Some(lists) = lists(reader) else {
        return error("the program has no description of the variables of FreeRTOS");
    };
    let mut tasks: Vec<(u32, ThreadState)> = Vec::new();
    for (list, state) in lists {
        for task in owners(list, reader) {
            if !tasks.iter().any(|(known, _)| *known == task) {
                tasks.push((task, state));
            }
        }
    }
    for task in &running {
        if !tasks.iter().any(|(known, _)| known == task) {
            tasks.push((*task, ThreadState::Running));
        }
    }
    tasks.truncate(MOST);
    let mut found: Vec<_> = tasks
        .into_iter()
        .filter_map(|(task, state)| {
            let core = running.iter().position(|known| *known == task);
            describe(task, state, core, running.len() > 1, reader)
        })
        .collect();
    found.sort_by(|a, b| {
        let key = |one: &Found| (-one.thread.priority, one.thread.name.clone(), one.thread.id);
        key(a).cmp(&key(b))
    });
    Ok(found)
}

/// The task of each core.
fn running(reader: &mut Reader) -> Vec<u32> {
    if let Some(task) = reader.pointer("pxCurrentTCB") {
        return if task == 0 { Vec::new() } else { vec![task] };
    }
    let tasks = (0..2).map_while(|core| reader.pointer(&format!("pxCurrentTCBs[{core}]")));
    tasks.take_while(|task| *task != 0).collect()
}

/// Addresses of the lists, with the state of the tasks in them.
fn lists(reader: &mut Reader) -> Option<Vec<(u32, ThreadState)>> {
    let size = reader.size("pxReadyTasksLists[0]")?;
    let count = reader.size("pxReadyTasksLists")? / size.max(1);
    let first = reader.address("pxReadyTasksLists")?;
    let ready = (0..count).rev().map(|index| first + index * size);
    let mut lists: Vec<_> = ready.map(|list| (list, ThreadState::Ready)).collect();
    for (name, state) in [
        ("xPendingReadyList", ThreadState::Ready),
        ("xPendingReadyList[0]", ThreadState::Ready),
        ("xPendingReadyList[1]", ThreadState::Ready),
        ("xSuspendedTaskList", ThreadState::Suspended),
        ("xTasksWaitingTermination", ThreadState::Ended),
        ("xDelayedTaskList1", ThreadState::Sleeping),
        ("xDelayedTaskList2", ThreadState::Sleeping),
    ] {
        // An array has the address of its first element.
        if let Some(list) = reader.address(name)
            && !lists.iter().any(|(known, _)| *known == list)
        {
            lists.push((list, state));
        }
    }
    Some(lists)
}

/// The tasks in a list.
fn owners(list: u32, reader: &mut Reader) -> Vec<u32> {
    let list = format!("((List_t *){list:#x})");
    let count = reader.number(&format!("{list}->uxNumberOfItems"));
    let count = count.unwrap_or(0).clamp(0, MOST as i64);
    let mut item = reader.pointer(&format!("{list}->xListEnd.pxNext"));
    let mut tasks = Vec::new();
    for _ in 0..count {
        let Some(at) = item.filter(|at| *at != 0) else {
            break;
        };
        let at = format!("((ListItem_t *){at:#x})");
        if let Some(task) = reader.pointer(&format!("{at}->pvOwner"))
            && task != 0
        {
            tasks.push(task);
        }
        item = reader.pointer(&format!("{at}->pxNext"));
    }
    tasks
}

fn describe(
    id: u32,
    state: ThreadState,
    core: Option<usize>,
    several: bool,
    reader: &mut Reader,
) -> Option<Found> {
    let task = format!("((TCB_t *){id:#x})");
    let start = reader.pointer(&format!("{task}->pxStack"))?;
    let top = reader.pointer(&format!("{task}->pxTopOfStack"))?;
    // Tasks that wait for an event have an entry in its list too.
    let waits = ["pvContainer", "pxContainer"].iter().any(|name| {
        let list = reader.pointer(&format!("{task}->xEventListItem.{name}"));
        list.is_some_and(|list| list != 0)
    });
    let notified = reader.number(&format!("{task}->ucNotifyState[0]"));
    let state = match state {
        _ if core.is_some() => ThreadState::Running,
        ThreadState::Suspended | ThreadState::Sleeping if waits || notified == Some(1) => {
            ThreadState::Waiting
        }
        state => state,
    };
    let size = size(&task, start, top, reader);
    let is_m33 = reader.core.architecture == Architecture::Arm && reader.core.is_mainline_v8();
    Some(Found {
        thread: Thread {
            id,
            name: reader
                .text(&format!("{task}->pcTaskName"))
                .unwrap_or_else(|| format!("{id:#010x}")),
            state,
            core: core.filter(|_| several).map(|core| core as u32),
            priority: reader.number(&format!("{task}->uxPriority")).unwrap_or(0) as i32,
            stack: size.map(|size| stack(start, size)),
            frame: 0,
            function: None,
            location: None,
        },
        pattern: Some(PATTERN),
        saved: saved::freertos(top, is_m33, reader),
    })
}

/// FreeRTOS knows only the lowest address of a stack, unless it was asked to
/// remember the other end.
fn size(task: &str, start: u32, top: u32, reader: &mut Reader) -> Option<u32> {
    let size = match reader.pointer(&format!("{task}->pxEndOfStack")) {
        // The highest address, which is a multiple of 8 or 16.
        Some(end) => end.checked_sub(start)?.next_multiple_of(4) + 4,
        None => {
            // The heap writes the size of each piece before it.
            reader.program.type_by_name("BlockLink_t")?;
            let size = reader.word(start.checked_sub(4)?)?;
            (size & USED != 0).then(|| (size & !USED).saturating_sub(8))?
        }
    };
    let fits = (16..=1 << 24).contains(&size) && (start..=start + size).contains(&top);
    fits.then_some(size)
}
